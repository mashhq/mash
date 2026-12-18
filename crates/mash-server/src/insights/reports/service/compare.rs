//! Python model equality without a second owned JSON tree or lossy integer casts.
use super::{Error, Result, Scalar, Work, analysis};
use mash_protocol::insights::reports::Definition;
use serde::Serialize;
use std::{
    collections::BTreeMap,
    io::{self, Write},
};

pub(super) fn scalar(left: &Scalar, right: &Scalar) -> bool {
    fn integer(value: &Scalar) -> Option<i64> {
        match value {
            Scalar::Integer(value) => Some(*value),
            Scalar::Boolean(value) => Some(i64::from(*value)),
            _ => None,
        }
    }
    let pair = integer(left)
        .zip(match right {
            Scalar::Number(number) => Some(*number),
            _ => None,
        })
        .or_else(|| {
            integer(right).zip(match left {
                Scalar::Number(number) => Some(*number),
                _ => None,
            })
        });
    if let Some((integer, number)) = pair {
        return number.fract() == 0.0
            && (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&number)
            && integer_float_equal(integer, number);
    }
    if let Some((left, right)) = integer(left).zip(integer(right)) {
        return left == right;
    }
    left == right
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "Integral float is checked within exact signed i64 bounds"
)]
fn integer_float_equal(integer: i64, number: f64) -> bool {
    integer == number as i64
}

pub(super) fn parameters(
    left: &BTreeMap<String, Scalar>,
    right: &BTreeMap<String, Scalar>,
    period: bool,
) -> bool {
    let retained = |key: &&String| !period || !matches!(key.as_str(), "from" | "to");
    left.keys()
        .filter(retained)
        .eq(right.keys().filter(retained))
        && left
            .iter()
            .filter(|(key, _)| retained(key))
            .all(|(key, value)| right.get(key).is_some_and(|other| scalar(value, other)))
}

struct Digest<'a, 'b> {
    hash: blake3::Hasher,
    work: &'a Work<'b>,
}
impl Write for Digest<'_, '_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.work
            .check()
            .map_err(|_| io::Error::other("report comparison stopped"))?;
        self.hash.update(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn digest(value: &impl Serialize, work: &Work<'_>) -> Result<blake3::Hash> {
    let mut writer = Digest {
        hash: blake3::Hasher::new(),
        work,
    };
    if serde_json::to_writer(&mut writer, value).is_err() {
        work.check()?;
        return Err(Error::InvalidRequest);
    }
    Ok(writer.hash.finalize())
}

pub(super) fn same(left: &impl Serialize, right: &impl Serialize, work: &Work<'_>) -> Result<bool> {
    Ok(digest(left, work)? == digest(right, work)?)
}

pub(super) fn analysis(
    value: &analysis::Options,
    definition: &Definition,
    work: &Work<'_>,
) -> Result<()> {
    let expected = definition.analysis.as_ref().ok_or(Error::InvalidRequest)?;
    work.allocation(
        super::super::bounds::options(value, work)?
            .saturating_add(super::super::bounds::options(expected, work)?),
    )?;
    let mut candidate = value.clone();
    let mut expected = expected.clone();
    if definition.period.is_some() {
        candidate
            .selection
            .start
            .clone_from(&expected.selection.start);
        candidate.selection.end.clone_from(&expected.selection.end);
    }
    normalize(&mut candidate)?;
    normalize(&mut expected)?;
    if same(&candidate, &expected, work)? {
        Ok(())
    } else {
        Err(Error::ReportConflict)
    }
}

fn normalize(options: &mut analysis::Options) -> Result<()> {
    // Python datetime equality compares aware instants, and float equality
    // merges signed zero. Only comparison copies are changed.
    for bound in [&mut options.selection.start, &mut options.selection.end]
        .into_iter()
        .flatten()
    {
        *bound = crate::insights::dates::parse(bound)
            .ok_or(Error::InvalidRequest)?
            .instant()
            .to_string();
    }
    let controls = &mut options.controls;
    for value in [
        &mut controls.keyword_diversity,
        &mut controls.category_threshold,
        &mut controls.qualification.min_weight,
    ] {
        if *value == 0.0 {
            *value = 0.0;
        }
    }
    if let Some(focus) = &mut controls.focus
        && focus.min_similarity == 0.0
    {
        focus.min_similarity = 0.0;
    }
    Ok(())
}

pub(super) fn chart(
    left: Option<&mash_protocol::insights::Chart>,
    right: Option<&mash_protocol::insights::Chart>,
    work: &Work<'_>,
) -> Result<bool> {
    match (left, right) {
        (None, None) => Ok(true),
        (Some(left), Some(right)) => {
            work.allocation(
                super::super::bounds::chart(left, work)?
                    .saturating_add(super::super::bounds::chart(right, work)?),
            )?;
            let mut left = left.clone();
            let mut right = right.clone();
            for chart in [&mut left, &mut right] {
                for value in chart.bins.iter_mut().flatten() {
                    if *value == 0.0 {
                        *value = 0.0;
                    }
                }
            }
            same(&left, &right, work)
        }
        _ => Ok(false),
    }
}

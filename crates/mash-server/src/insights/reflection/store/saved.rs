//! Private on-disk envelopes; shared domain models retain their wire schema.
use super::{Error, Resolved, Result, Work};
use mash_protocol::insights::reflection::{
    ChatRef, Context, Period, Pushback, StaleReason, Writeup,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, Write};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct RecordRef {
    pub source_id: String,
    pub record_id: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct SavedReflection<W = Writeup> {
    #[serde(default = "two")]
    pub format_version: u32,
    pub nodes: Option<Vec<String>>,
    pub period: Period,
    pub history_fingerprint: String,
    pub source_revision: String,
    pub saved_at: String,
    pub chats: Vec<ChatRef>,
    pub writeup: W,
    #[serde(default)]
    pub month_fingerprint: Option<String>,
    #[serde(default)]
    pub records: Vec<RecordRef>,
    #[serde(default)]
    pub memory_fingerprint: Option<String>,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct StaleWriteup<W = Writeup> {
    pub saved_at: String,
    pub stale_reason: StaleReason,
    pub writeup: W,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields, bound(deserialize = "W: Deserialize<'de>"))]
pub(in super::super) struct SavedFacts<W = Writeup> {
    #[serde(default = "two")]
    pub format_version: u32,
    pub nodes: Option<Vec<String>>,
    pub period: Period,
    pub fingerprint: String,
    pub code: String,
    pub saved_at: String,
    pub context: Context,
    #[serde(default)]
    pub stale_writeup: Option<StaleWriteup<W>>,
    #[serde(default)]
    pub scores: Option<String>,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct SavedScores {
    #[serde(default = "one")]
    pub format_version: u32,
    pub nodes: Option<Vec<String>>,
    pub period: Period,
    pub saved_at: String,
    #[serde(serialize_with = "super::score_bytes::serialize")]
    pub pushback: Pushback,
}
fn one() -> u32 {
    1
}
fn two() -> u32 {
    2
}

pub(super) fn reflection(raw: &[u8], work: &Work<'_>) -> Result<SavedReflection> {
    admit(raw, work)?;
    let wire: SavedReflection<&serde_json::value::RawValue> = decode(raw)?;
    let writeup = super::decode_writeup(wire.writeup, work, super::Mode::Stored)?;
    Ok(SavedReflection {
        format_version: wire.format_version,
        nodes: wire.nodes,
        period: wire.period,
        history_fingerprint: wire.history_fingerprint,
        source_revision: wire.source_revision,
        saved_at: wire.saved_at,
        chats: wire.chats,
        writeup,
        month_fingerprint: wire.month_fingerprint,
        records: wire.records,
        memory_fingerprint: wire.memory_fingerprint,
    })
}
pub(super) fn facts(raw: &[u8], work: &Work<'_>) -> Result<SavedFacts> {
    admit(raw, work)?;
    let wire: SavedFacts<&serde_json::value::RawValue> = decode(raw)?;
    let stale_writeup = wire
        .stale_writeup
        .map(|wire| -> Result<_> {
            Ok(StaleWriteup {
                saved_at: wire.saved_at,
                stale_reason: wire.stale_reason,
                writeup: super::decode_writeup(wire.writeup, work, super::Mode::Stored)?,
            })
        })
        .transpose()?;
    Ok(SavedFacts {
        format_version: wire.format_version,
        nodes: wire.nodes,
        period: wire.period,
        fingerprint: wire.fingerprint,
        code: wire.code,
        saved_at: wire.saved_at,
        context: wire.context,
        stale_writeup,
        scores: wire.scores,
    })
}

fn format(valid: bool) -> Result<()> {
    if valid {
        Ok(())
    } else {
        Err(Error::InvalidReflection(
            "The saved reflection format is unsupported.",
        ))
    }
}
impl SavedReflection {
    pub(super) fn validate(&self, work: &Work<'_>) -> Result<()> {
        format(self.format_version == 2)?;
        super::writeup_shape(&self.writeup, work)
    }
}
impl SavedFacts {
    pub(super) fn validate(&self, work: &Work<'_>) -> Result<()> {
        format(self.format_version == 2)?;
        super::shape::context_shape(&self.context, work)?;
        if let Some(value) = &self.stale_writeup {
            super::writeup_shape(&value.writeup, work)?;
        }
        Ok(())
    }
}
impl SavedScores {
    pub(super) fn validate(&self, work: &Work<'_>) -> Result<()> {
        format(self.format_version == 1)?;
        super::pushback_shape(&self.pushback, work)
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "map_err consumes the parent error at this storage boundary"
)]
pub(super) fn period_error(error: super::super::Error) -> Error {
    match error {
        super::super::Error::Work(error) => Error::Work(error),
        _ => Error::InvalidReflection("The saved reflection period is invalid."),
    }
}
pub(super) fn identity(
    saved_nodes: Option<&[String]>,
    saved_period: &Period,
    nodes: Option<&[String]>,
    period: &Resolved,
    work: &Work<'_>,
) -> Result<()> {
    let saved = super::super::period::resolve(saved_period, work).map_err(period_error)?;
    if saved_nodes != nodes || saved.identity != period.identity {
        return Err(Error::InvalidReflection(
            "The saved reflection identity does not match.",
        ));
    }
    Ok(())
}
pub(super) fn decode<'a, T: serde::Deserialize<'a>>(raw: &'a [u8]) -> Result<T> {
    serde_json::from_slice(raw)
        .map_err(|_| Error::InvalidReflection("The saved reflection format is unsupported."))
}
pub(in super::super) fn admit(raw: &[u8], work: &Work<'_>) -> Result<()> {
    work.check()?;
    let remaining = work
        .max_bytes
        .checked_sub(raw.len().saturating_mul(2).saturating_add(64 * 1024))
        .ok_or(super::topics::Error::Budget)?;
    crate::insights::budget::records(raw, remaining).map_err(|refusal| match refusal {
        crate::insights::budget::Refusal::Invalid => {
            Error::InvalidReflection("The saved reflection format is unsupported.")
        }
        crate::insights::budget::Refusal::TooLarge => Error::Work(super::topics::Error::Budget),
    })?;
    let raw: &serde_json::value::RawValue = serde_json::from_slice(raw)
        .map_err(|_| Error::InvalidReflection("The saved reflection format is unsupported."))?;
    super::objects::records(raw, work, 0)?;
    work.check()?;
    Ok(())
}
pub(super) fn older(raw: &[u8]) -> bool {
    #[derive(Deserialize)]
    struct Version {
        format_version: i64,
    }
    if raw.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{') {
        return false;
    }
    serde_json::from_slice::<Version>(raw).is_ok_and(|value| value.format_version < 2)
}
pub(super) fn digest(raw: &[u8]) -> String {
    super::super::hex(&Sha256::digest(raw))
}

pub(in super::super) fn encode(
    value: &impl Serialize,
    limit: usize,
    work: &Work<'_>,
) -> Result<Vec<u8>> {
    struct Output<'a, 'b> {
        bytes: Vec<u8>,
        limit: usize,
        work: &'a Work<'b>,
        failure: Option<super::topics::Error>,
    }
    impl Write for Output<'_, '_> {
        fn write(&mut self, raw: &[u8]) -> io::Result<usize> {
            self.work
                .check()
                .map_err(|_| io::Error::other("reflection work stopped"))?;
            if raw.len() > self.limit.saturating_sub(self.bytes.len()) {
                return Err(io::Error::other("reflection file limit"));
            }
            if let Err(error) = self.work.allocation(
                self.bytes
                    .len()
                    .saturating_add(raw.len())
                    .saturating_mul(2)
                    .saturating_add(64 * 1024),
            ) {
                self.failure = Some(error);
                return Err(io::Error::other("reflection allocation budget"));
            }
            if self.bytes.try_reserve(raw.len()).is_err() {
                self.failure = Some(super::topics::Error::Budget);
                return Err(io::Error::other("reflection allocation failed"));
            }
            self.bytes.extend_from_slice(raw);
            Ok(raw.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    work.check()?;
    let mut output = Output {
        bytes: Vec::new(),
        limit,
        work,
        failure: None,
    };
    if serde_json::to_writer(&mut output, value).is_err() {
        work.check()?;
        if let Some(error) = output.failure {
            return Err(error.into());
        }
        return Err(Error::ReflectionLimit(
            "The reflection exceeds the saved size limit.",
        ));
    }
    Ok(output.bytes)
}

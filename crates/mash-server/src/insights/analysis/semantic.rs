//! Installed embedding identity joins and explicit semantic guidance only.
mod focus;
mod math;
pub(super) use math::batch_bytes;
#[cfg(test)]
mod tests;

use super::{
    prepare::Prepared,
    topics::{self, Work, matrix::Dense},
};
use mash_protocol::insights::analysis::{
    EmbeddingBatch, FocusExcluded, Member, Options, PreparedUnit,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug)]
pub(super) enum Error {
    Work(topics::Error),
    EmbeddingsRequired,
    InvalidEmbeddings(&'static str),
    InvalidCategory,
    MissingGuidance,
}
impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Work(error) => write!(formatter, "semantic work stopped: {error:?}"),
            Self::EmbeddingsRequired => {
                formatter.write_str("this analysis needs the installed embedding model")
            }
            Self::InvalidEmbeddings(reason) => formatter.write_str(reason),
            Self::InvalidCategory => {
                formatter.write_str("category descriptions/examples produce a zero centroid")
            }
            Self::MissingGuidance => formatter.write_str("selected semantic guidance is missing"),
        }
    }
}
impl std::error::Error for Error {}

impl From<topics::Error> for Error {
    fn from(error: topics::Error) -> Self {
        Self::Work(error)
    }
}
type Result<T> = std::result::Result<T, Error>;

/// Rows stay in prepared guidance order. Python's dictionary lookup retains
/// the last value when distinct fingerprints happen to share a guidance key.
pub(super) struct Guidance {
    keys: Vec<String>,
    vectors: Dense,
    baseline: usize,
}
impl Guidance {
    fn new(
        items: &[mash_protocol::insights::analysis::Guidance],
        rows: &[f64],
        dimensions: usize,
        baseline: usize,
        work: &Work<'_>,
    ) -> Result<Self> {
        let mut keys = Vec::new();
        let mut positions = BTreeMap::new();
        let mut vectors = Dense::zeros(items.len(), dimensions, work)?;
        for (row, item) in items.iter().enumerate() {
            work.check()?;
            let next = keys.len();
            let index = *positions.entry(item.key.as_str()).or_insert_with(|| {
                keys.push(item.key.clone());
                next
            });
            vectors.values[index * dimensions..(index + 1) * dimensions]
                .copy_from_slice(&rows[row * dimensions..(row + 1) * dimensions]);
        }
        vectors.rows = keys.len();
        vectors.values.truncate(keys.len() * dimensions);
        Ok(Self {
            keys,
            vectors,
            baseline,
        })
    }

    fn get(&self, key: &str) -> Result<&[f64]> {
        self.keys
            .iter()
            .rposition(|candidate| candidate == key)
            .map(|index| self.vectors.row(index))
            .ok_or(Error::MissingGuidance)
    }
}

pub(super) struct Inputs {
    pub(super) prepared: Prepared,
    pub(super) vectors: Dense,
    pub(super) guidance: Guidance,
    pub(super) excluded: Vec<FocusExcluded>,
}

fn member(unit: PreparedUnit) -> Member {
    Member {
        reference: unit.reference,
        title: unit.title,
        timestamps: unit.timestamps,
        first_message_id: unit.first_message_id,
        project: unit.project,
        project_known: true,
        context_refs: unit.context_refs,
        weight: None,
        cluster_id: None,
        ungrouped_reason: None,
        x: None,
        y: None,
    }
}

/// The service supplies already-authorized prepared data, never caller identity
/// as authority. Batch recipe restrictions remain with installed model ingress.
pub(super) fn inputs(
    prepared: Prepared,
    options: &Options,
    batch: Option<&EmbeddingBatch>,
    work: &Work<'_>,
) -> Result<Inputs> {
    work.check()?;
    let batch = batch.ok_or(Error::EmbeddingsRequired)?;
    let count = prepared
        .units
        .len()
        .checked_add(prepared.guidance.len())
        .ok_or(topics::Error::Budget)?;
    if !(1..=65_536).contains(&batch.dimensions) {
        return Err(Error::InvalidEmbeddings(
            "embedding dimensions are outside the wire bound",
        ));
    }
    let baseline = math::admit(&prepared, options, batch, work)?;
    let mut by_id = BTreeMap::new();
    for vector in &batch.vectors {
        work.check()?;
        if by_id
            .insert(vector.fingerprint.as_str(), vector.values.as_slice())
            .is_some()
        {
            return Err(Error::InvalidEmbeddings(
                "embedding identities differ from selected units and guidance",
            ));
        }
    }
    let identities: Vec<_> = prepared
        .units
        .iter()
        .map(|unit| unit.fingerprint.as_str())
        .chain(
            prepared
                .guidance
                .iter()
                .map(|item| item.fingerprint.as_str()),
        )
        .collect();
    let expected: BTreeSet<_> = identities.iter().copied().collect();
    if expected.len() != count || by_id.keys().copied().collect::<BTreeSet<_>>() != expected {
        return Err(Error::InvalidEmbeddings(
            "embedding identities differ from selected units and guidance",
        ));
    }
    let mut normalized = Dense::zeros(count, batch.dimensions, work)?;
    for (index, fingerprint) in identities.into_iter().enumerate() {
        work.check()?;
        let values = by_id[fingerprint];
        if values.len() != batch.dimensions {
            return Err(Error::InvalidEmbeddings(
                "embedding dimensions do not match the recipe",
            ));
        }
        math::normalize(
            values,
            &mut normalized.values[index * batch.dimensions..(index + 1) * batch.dimensions],
            work,
        )?;
    }
    let split = prepared.units.len() * batch.dimensions;
    let guidance = Guidance::new(
        &prepared.guidance,
        &normalized.values[split..],
        batch.dimensions,
        baseline,
        work,
    )?;
    normalized.values.truncate(split);
    normalized.rows = prepared.units.len();
    let (prepared, normalized, excluded) = if let Some(focus) = &options.controls.focus {
        focus::apply(prepared, &normalized, &guidance, focus, work)?
    } else {
        (prepared, normalized, Vec::new())
    };
    Ok(Inputs {
        prepared,
        vectors: normalized,
        guidance,
        excluded,
    })
}

pub(super) fn category_vectors(
    options: &Options,
    guidance: &Guidance,
    work: &Work<'_>,
) -> Result<Dense> {
    work.allocation(
        guidance
            .baseline
            .checked_add(
                work.elements(options.controls.categories.len(), guidance.vectors.columns)?
                    .saturating_mul(24),
            )
            .ok_or(topics::Error::Budget)?,
    )?;
    let mut centers = Dense::zeros(
        options.controls.categories.len(),
        guidance.vectors.columns,
        work,
    )?;
    for (index, category) in options.controls.categories.iter().enumerate() {
        work.check()?;
        let mut rows = vec![guidance.get(&format!("category:{}:description", category.id))?];
        for example in 0..category.examples.len() {
            rows.push(guidance.get(&format!("category:{}:example:{example}", category.id))?);
        }
        let center = &mut centers.values[index * centers.columns..(index + 1) * centers.columns];
        math::centroid(&rows, center, work)?;
    }
    Ok(centers)
}

/// Actual supplied-category similarities; classification/result assembly stays
/// with the topic consumer and does not change these signed measured scores.
pub(super) fn category_scores(inputs: &Inputs, centers: &Dense, work: &Work<'_>) -> Result<Dense> {
    let vectors = &inputs.vectors;
    if vectors.columns != centers.columns {
        return Err(Error::InvalidEmbeddings("category dimensions differ"));
    }
    let count = work.elements(vectors.rows, centers.rows)?;
    work.allocation(
        inputs.guidance.baseline.saturating_add(
            vectors
                .values
                .len()
                .saturating_add(centers.values.len())
                .saturating_add(count)
                .saturating_mul(8),
        ),
    )?;
    let mut scores = Dense::zeros(vectors.rows, centers.rows, work)?;
    for row in 0..vectors.rows {
        for column in 0..centers.rows {
            work.check()?;
            scores.values[row * centers.rows + column] =
                math::dot(vectors.row(row), centers.row(column), work)?.clamp(-1.0, 1.0);
        }
    }
    Ok(scores)
}

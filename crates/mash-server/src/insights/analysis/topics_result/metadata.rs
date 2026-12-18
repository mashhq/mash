//! Fit memory admission, reproducibility and source-linked member leaves.
use super::{Error, Fitted, Run, Work};
use crate::insights::analysis::prepare::Prepared;
use mash_protocol::insights::analysis::{
    AnalysisPresentation, EmbeddingBatch, Member, Operation, Options, PreparedUnit, Provenance,
    TopicAlgorithm, Unit, UnitRef,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    io::{self, Write},
};

fn add(total: usize, value: usize) -> Result<usize, Error> {
    total.checked_add(value).ok_or(Error::Budget)
}
fn multiply(value: usize, count: usize) -> Result<usize, Error> {
    value.checked_mul(count).ok_or(Error::Budget)
}
fn reference(value: &UnitRef) -> Result<usize, Error> {
    add(
        add(value.source_id.capacity(), value.chat_id.capacity())?,
        value.turn_id.as_ref().map_or(0, String::capacity),
    )
}
fn encoded(value: &impl Serialize, work: &Work<'_>) -> Result<usize, Error> {
    struct Counter<'a, 'b> {
        bytes: usize,
        work: &'a Work<'b>,
    }
    impl Write for Counter<'_, '_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.bytes = self
                .bytes
                .checked_add(bytes.len())
                .ok_or_else(|| io::Error::other("analysis allocation overflow"))?;
            self.work
                .allocation(self.bytes)
                .map_err(|_| io::Error::other("analysis interrupted"))?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut counter = Counter { bytes: 0, work };
    if serde_json::to_writer(&mut counter, value).is_err() {
        work.check()?;
        return Err(Error::Budget);
    }
    Ok(counter.bytes)
}

pub(in super::super) fn admit(
    prepared: &Prepared,
    options: &Options,
    run: &Run,
    work: &Work<'_>,
) -> Result<usize, Error> {
    work.check()?;
    if run.id.len() != 32
        || !run.id.bytes().all(|byte| byte.is_ascii_hexdigit())
        || run.executed_at.parse::<jiff::Timestamp>().is_err()
    {
        return Err(Error::Invalid("invalid analysis run metadata"));
    }
    let mut bytes = 16384;
    for measured in [
        encoded(options, work)?,
        encoded(&prepared.scope, work)?,
        encoded(&prepared.sources, work)?,
        encoded(&prepared.warnings, work)?,
        encoded(&prepared.guidance, work)?,
    ] {
        bytes = add(bytes, multiply(measured, 4)?)?;
    }
    let mut maximum_reference = 0;
    for (index, unit) in prepared
        .units
        .iter()
        .chain(&prepared.acknowledgement_excluded)
        .enumerate()
    {
        if index % 256 == 0 {
            work.check()?;
        }
        let identity = reference(&unit.reference)?;
        maximum_reference = maximum_reference.max(identity);
        let mut size = add(512, identity)?;
        for value in [&unit.title, &unit.fingerprint] {
            size = add(size, value.capacity())?;
        }
        for value in [&unit.project, &unit.first_message_id] {
            size = add(size, value.as_ref().map_or(0, String::capacity))?;
        }
        size = add(size, multiply(unit.timestamps.capacity(), 8)?)?;
        size = add(
            size,
            multiply(unit.context_refs.capacity(), size_of::<UnitRef>())?,
        )?;
        for context in &unit.context_refs {
            size = add(size, reference(context)?)?;
        }
        bytes = add(bytes, multiply(size, 3)?)?;
    }
    // Excluded acknowledgement text is not part of the fitted contents vector.
    for unit in &prepared.acknowledgement_excluded {
        bytes = add(bytes, unit.content.capacity())?;
    }
    bytes = add(bytes, multiply(maximum_reference, 150)?)?;
    work.allocation(bytes)?;
    Ok(bytes)
}

pub(super) fn fitted(
    fit: &Fitted,
    contents: &[String],
    baseline: usize,
    work: &Work<'_>,
) -> Result<(), Error> {
    let mut bytes = baseline;
    for values in [
        &fit.weights.values,
        &fit.components.values,
        &fit.evidence.values,
    ] {
        bytes = add(bytes, multiply(values.capacity(), 8 * 6)?)?;
    }
    let mut largest_word = 0;
    for (index, value) in contents.iter().chain(&fit.words).enumerate() {
        if index % 256 == 0 {
            work.check()?;
        }
        bytes = add(bytes, add(value.capacity(), 64)?)?;
    }
    for word in &fit.words {
        largest_word = largest_word.max(word.capacity());
    }
    bytes = add(bytes, multiply(largest_word, 1800)?)?;
    work.allocation(bytes)
}

pub(in super::super) fn fingerprint(
    units: &[PreparedUnit],
    work: &Work<'_>,
) -> Result<String, Error> {
    let mut hash = Sha256::new();
    for (index, unit) in units.iter().enumerate() {
        if index % 256 == 0 {
            work.check()?;
        }
        if index != 0 {
            hash.update(b"\n");
        }
        hash.update(unit.fingerprint.as_bytes());
    }
    let mut value = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(value, "{byte:02x}")
            .map_err(|_| Error::Invalid("could not encode input fingerprint"))?;
    }
    Ok(value)
}

pub(in super::super) fn member(unit: PreparedUnit) -> Member {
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

pub(in super::super) fn provenance(
    prepared: &mut Prepared,
    options: Options,
    run: Run,
    algorithm: String,
    input_fingerprint: String,
) -> Provenance {
    let mut software = BTreeMap::from([(
        "mash-server".to_owned(),
        env!("CARGO_PKG_VERSION").to_owned(),
    )]);
    if matches!(options.controls.topic_algorithm, TopicAlgorithm::Nmf) {
        software.insert("nalgebra".to_owned(), "0.35.0".to_owned());
    }
    Provenance {
        operation: Operation::Topics,
        source_revision: std::mem::take(&mut prepared.source_revision),
        scope: prepared.scope.take(),
        excluded_undated_messages: prepared.excluded_undated_messages,
        excluded_automated_messages: prepared.excluded_automated_messages,
        sources: std::mem::take(&mut prepared.sources),
        executed_at: run.executed_at,
        run_id: run.id,
        request: options,
        input_fingerprint,
        algorithm,
        software,
        recipe: "canonical-dialogue-v1;ordered-messages;no-tool-content".to_owned(),
        embedding_recipe: None,
        embedding_model: None,
        device: "cpu".to_owned(),
        precision: "float64".to_owned(),
        presentation: AnalysisPresentation::default(),
        topic_merges: Vec::new(),
    }
}

pub(super) fn embedding(provenance: &mut Provenance, batch: Option<&EmbeddingBatch>) {
    if let Some(batch) = batch {
        provenance.embedding_recipe = Some(batch.recipe.clone());
        provenance.embedding_model = Some(batch.model.clone());
        provenance.device.clone_from(&batch.device);
    }
}

pub(super) fn notices(
    fit: &Fitted,
    broad: &[bool],
    options: &Options,
    work: &Work<'_>,
) -> Result<Vec<String>, Error> {
    let mut notices = vec![
        "Topic weights describe overlapping mixtures and sum to one per supported unit.".to_owned(),
        "Supporting examples are chosen by how closely their wording matches each theme."
            .to_owned(),
    ];
    if broad.iter().any(|broad| *broad) {
        notices.push("Themes marked Broad each hold over 2.5 times an even share of the topic weight. They usually collect general conversation rather than one subject, so they are listed last; check their supporting dialogue.".to_owned());
    }
    if matches!(options.controls.topic_algorithm, TopicAlgorithm::Nmf) {
        let mut unsupported = 0;
        for row in 0..fit.weights.rows {
            if row % 256 == 0 {
                work.check()?;
            }
            if fit.weights.row(row).iter().all(|weight| *weight == 0.0) {
                unsupported += 1;
            }
        }
        if unsupported != 0 {
            let unit = match options.unit {
                Unit::Chat => "chat",
                Unit::Turn => "turn",
            };
            let plural = if unsupported == 1 { "" } else { "s" };
            notices.push(format!("Too little topic evidence to assign a theme to {unsupported} {unit}{plural}. Their original messages remain available as unclassified."));
        }
    }
    if fit.nmf_iteration_limit {
        notices.push(
            "NMF reached its iteration limit. Inspect the themes before using them.".to_owned(),
        );
    }
    Ok(notices)
}

//! Conservative live-stage sizes admitted by the one request-owned Work bound.
use super::{Error, Result, Work, select::Corpus};
use mash_protocol::{analytics::Dataset, insights::analysis::Options};

fn sum(mut values: impl Iterator<Item = usize>) -> Result<usize> {
    values.try_fold(0_usize, |total, length| {
        total
            .checked_add(length)
            .ok_or_else(|| Error::Budget.into())
    })
}

pub(super) fn input(data: &Dataset, options: &Options, work: &Work<'_>) -> Result<usize> {
    let rows = sum([
        data.sources.len(),
        data.chats.len(),
        data.messages.len(),
        data.turns.len(),
        data.memories.len(),
        data.evidence.len(),
        data.tool_calls.len(),
    ]
    .into_iter())?;
    let text = sum(data.messages.iter().flat_map(|row| {
        [
            row.content.len(),
            row.dialogue_text.as_ref().map_or(0, String::len),
        ]
    }))?;
    let sources = sum(data.sources.iter().flat_map(|source| {
        [
            source.id.len(),
            source.node.len(),
            source.record_revision.len(),
        ]
    }))?;
    let warnings = sum(data.warnings.iter().map(String::len))?;
    let guidance = sum(options.controls.categories.iter().flat_map(|category| {
        std::iter::once(category.description.len()).chain(category.examples.iter().map(String::len))
    }))?
    .checked_add(
        options
            .controls
            .focus
            .as_ref()
            .map_or(0, |focus| focus.description.len()),
    )
    .ok_or(Error::Budget)?;
    let scope =
        data.scope
            .as_ref()
            .map_or(Ok(0), |scope| -> Result<usize> {
                let refs = sum(scope
                    .chats
                    .iter()
                    .flatten()
                    .flat_map(|r| [r.source_id.len(), r.chat_id.len(), 128])
                    .chain(scope.turns.iter().flatten().flat_map(|r| {
                        [r.source_id.len(), r.chat_id.len(), r.turn_id.len(), 128]
                    })))?;
                let terms = sum([
                    &scope.projects,
                    &scope.exporters,
                    &scope.sources,
                    &scope.topics,
                    &scope.subjects,
                ]
                .into_iter()
                .flatten()
                .flatten()
                .map(|text| text.len().saturating_add(32)))?;
                refs.checked_add(terms).ok_or_else(|| Error::Budget.into())
            })?;
    let metadata = sources
        .checked_add(warnings)
        .and_then(|bytes| bytes.checked_add(guidance))
        .and_then(|bytes| bytes.checked_add(scope))
        .and_then(|bytes| bytes.checked_add(data.source_revision.len()))
        .ok_or(Error::Budget)?;
    let bytes = rows
        .checked_mul(1024)
        .and_then(|bytes| {
            text.checked_mul(32)
                .and_then(|text| bytes.checked_add(text))
        })
        .and_then(|bytes| {
            metadata
                .checked_mul(8)
                .and_then(|metadata| bytes.checked_add(metadata))
        })
        .and_then(|bytes| bytes.checked_add(8 * 1024 * 1024))
        .ok_or(Error::Budget)?;
    work.allocation(bytes)?;
    Ok(bytes)
}

pub(super) fn output(selected: &Corpus<'_>, baseline: usize, work: &Work<'_>) -> Result<usize> {
    let mut metadata = 0_usize;
    for (key, rows) in &selected.messages {
        work.check()?;
        let chat = selected.chats[&(key.0, key.1)];
        let title = chat
            .title
            .as_ref()
            .filter(|title| !title.is_empty())
            .unwrap_or(&chat.id);
        let size = sum([
            key.0.len(),
            key.1.len(),
            key.2.map_or(0, str::len),
            title.len(),
            chat.project.as_ref().map_or(0, String::len),
            rows.iter()
                .min_by_key(|row| row.row.ordinal)
                .map_or(0, |row| row.row.id.len()),
        ]
        .into_iter())?;
        metadata = metadata.checked_add(size).ok_or(Error::Budget)?;
    }
    let total = metadata
        .checked_mul(8)
        .and_then(|bytes| baseline.checked_add(bytes))
        .ok_or(Error::Budget)?;
    work.allocation(total)?;
    Ok(total)
}

pub(super) fn borrowed(baseline: usize, extra: usize, work: &Work<'_>) -> Result<()> {
    work.allocation(
        extra
            .checked_mul(8)
            .and_then(|extra| baseline.checked_add(extra))
            .ok_or(Error::Budget)?,
    )?;
    Ok(())
}

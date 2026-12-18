//! Admission before copying fitted metadata, term rows or period expansions.
use super::{AnalysisPresentation, AnalysisResult, Error, Result, View, Work, topics};
use serde::Serialize;
use std::io::{self, Write};

struct Count<'a, 'b> {
    bytes: usize,
    limit: usize,
    work: &'a Work<'b>,
    error: Option<Error>,
}
impl Write for Count<'_, '_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if let Err(error) = self.work.check() {
            self.error = Some(Error::Work(error));
            return Err(io::Error::other("presentation work stopped"));
        }
        if let Some(bytes) = self
            .bytes
            .checked_add(data.len())
            .filter(|bytes| *bytes <= self.limit)
        {
            self.bytes = bytes;
        } else {
            self.error = Some(Error::ResponseBudget);
            return Err(io::Error::other("presentation byte bound"));
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn size<T: Serialize>(value: &T, limit: usize, work: &Work<'_>) -> Result<usize> {
    let mut counter = Count {
        bytes: 0,
        limit,
        work,
        error: None,
    };
    if serde_json::to_writer(&mut counter, value).is_err() {
        return Err(counter
            .error
            .unwrap_or(Error::Invalid("invalid presentation serialization")));
    }
    Ok(counter.bytes)
}

pub(super) fn input(result: &AnalysisResult, work: &Work<'_>) -> Result<usize> {
    let bytes = size(result, work.max_bytes, work).map_err(|error| match error {
        Error::ResponseBudget => Error::Work(topics::Error::Budget),
        other => other,
    })?;
    work.allocation(bytes.saturating_mul(16))?;
    Ok(bytes)
}

pub(super) fn rows(
    view: &View<'_>,
    count: usize,
    text_bytes: usize,
    presentation: &AnalysisPresentation,
    work: &Work<'_>,
) -> Result<()> {
    let provenance = size(view.provenance, work.max_bytes, work)?;
    let presentation = size(presentation, work.max_bytes, work)?;
    work.allocation(
        view.input_bytes
            .saturating_mul(16)
            .saturating_add(provenance.saturating_mul(16))
            .saturating_add(presentation.saturating_mul(16))
            .saturating_add(count.saturating_mul(512))
            .saturating_add(text_bytes.saturating_mul(8)),
    )?;
    Ok(())
}

pub(super) fn combined(
    view: &View<'_>,
    presentation: &AnalysisPresentation,
    work: &Work<'_>,
) -> Result<()> {
    let terms = view.topics.iter().try_fold(0_usize, |count, topic| {
        work.check()?;
        count
            .checked_add(topic.terms.len())
            .ok_or(topics::Error::Budget)
    })?;
    let charts = view
        .topics
        .iter()
        .filter(|topic| !topic.terms.is_empty())
        .count()
        .saturating_add(2);
    let visible = view.visible(presentation).count();
    let periods = if visible == 0 {
        0
    } else {
        super::timeline::periods(view, &super::TimelineInterval::Week, work)?.len()
    };
    let count = periods
        .saturating_mul(visible)
        .saturating_add(terms)
        .saturating_add(view.topics.len());
    let label_bytes = view
        .topics
        .iter()
        .map(|topic| topic.label.len())
        .max()
        .unwrap_or(0)
        .max(
            presentation
                .labels
                .iter()
                .map(|entry| entry.label.len())
                .max()
                .unwrap_or(0),
        );
    let metadata = size(view.provenance, work.max_bytes, work)?.saturating_add(size(
        presentation,
        work.max_bytes,
        work,
    )?);
    work.allocation(
        view.input_bytes
            .saturating_mul(32)
            .saturating_add(metadata.saturating_mul(charts).saturating_mul(16))
            .saturating_add(
                count
                    .saturating_mul(label_bytes.saturating_add(512))
                    .saturating_mul(8),
            ),
    )?;
    Ok(())
}

pub(super) fn response<T: Serialize>(value: &T, limit: u32, work: &Work<'_>) -> Result<()> {
    size(value, limit as usize, work)?;
    Ok(())
}

pub(super) fn retained(
    charts: &std::collections::BTreeMap<String, super::ResultSet>,
    work: &Work<'_>,
) -> Result<usize> {
    size(charts, work.max_bytes, work)
}

pub(super) fn presentation(value: &AnalysisPresentation, work: &Work<'_>) -> Result<usize> {
    size(value, work.max_bytes, work)
}

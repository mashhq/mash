//! Renderer-neutral views over actual, immutable fitted topic results.
mod bounds;
mod calendar;
mod charts;
#[cfg(test)]
mod clusters;
mod phases;
#[cfg(test)]
mod tests;
mod timeline;

use super::topics::{self, Work};
use mash_protocol::{
    analytics::{Column, Scalar},
    insights::{
        Chart, ChartKind, ChartOrientation, Provenance as ResultProvenance, ResultSet,
        analysis::{
            AnalysisPresentation, Member, Provenance, QualificationStatus, ScoreKind,
            TimelineInterval, Topic, Unit,
        },
        analysis_result::Result as AnalysisResult,
    },
};
use std::collections::BTreeMap;

#[derive(Debug)]
pub(super) enum Error {
    Work(topics::Error),
    WrongResult,
    UnknownTopic,
    TermsUnavailable { filtered: bool },
    InvalidTopics(&'static str),
    TimelineTooLarge,
    Invalid(&'static str),
    ResponseBudget,
}
impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Work(error) => write!(formatter, "presentation work stopped: {error:?}"),
            Self::WrongResult => formatter.write_str("topic presentation requires a topics result"),
            Self::UnknownTopic => formatter.write_str("this topic does not exist in this run"),
            Self::TermsUnavailable { filtered } => formatter.write_str(if *filtered {
                "this theme has no display terms; review matching chats or label exclusions"
            } else {
                "rerun this analysis to obtain measured term weights"
            }),
            Self::InvalidTopics(message) | Self::Invalid(message) => formatter.write_str(message),
            Self::TimelineTooLarge => formatter.write_str("the timeline exceeds 10000 periods or phases; choose a wider interval or narrower date selection"),
            Self::ResponseBudget => {
                formatter.write_str("analysis response exceeds its byte budget")
            }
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

/// A borrowed view of the actual enum, never a second wire representation.
struct View<'a> {
    unit: Unit,
    topics: &'a [Topic],
    units: &'a [Member],
    weights: &'a BTreeMap<String, Vec<f64>>,
    provenance: &'a Provenance,
    charts: &'a BTreeMap<String, ResultSet>,
    score_kind: &'a ScoreKind,
    input_bytes: usize,
    run_id: &'a str,
    coverage: &'a mash_protocol::insights::analysis::Coverage,
    warnings: &'a [String],
}
impl<'a> View<'a> {
    fn new(result: &'a AnalysisResult, work: &Work<'_>) -> Result<Self> {
        work.check()?;
        let AnalysisResult::Topics {
            unit,
            topics,
            units,
            topic_weights,
            provenance,
            charts,
            score_kind,
            run_id,
            coverage,
            warnings,
            ..
        } = result
        else {
            return Err(Error::WrongResult);
        };
        let input_bytes = bounds::input(result, work)?;
        Ok(Self {
            unit: *unit,
            topics,
            units,
            weights: topic_weights,
            provenance,
            charts,
            score_kind,
            input_bytes,
            run_id,
            coverage,
            warnings,
        })
    }

    fn presentation(
        &self,
        requested: Option<&AnalysisPresentation>,
        work: &Work<'_>,
    ) -> Result<AnalysisPresentation> {
        let stored = self
            .charts
            .get("summary")
            .and_then(|summary| match &summary.provenance {
                ResultProvenance::Analysis(provenance) => Some(&provenance.presentation),
                ResultProvenance::Query(_) => None,
            });
        let fallback = AnalysisPresentation::default();
        let selected = requested.or(stored).unwrap_or(&fallback);
        selected
            .validate()
            .map_err(|_| Error::Invalid("invalid analysis presentation"))?;
        // CPython str.strip additionally considers C0 separators whitespace.
        if selected
            .labels
            .iter()
            .any(|entry| blank(&entry.signature) || blank(&entry.label))
            || selected.word_colors.iter().any(|entry| blank(&entry.term))
        {
            return Err(Error::Invalid("blank analysis presentation text"));
        }
        bounds::rows(self, 0, 0, selected, work)?;
        Ok(selected.clone())
    }

    fn visible(&self, presentation: &AnalysisPresentation) -> impl Iterator<Item = &Topic> {
        self.topics.iter().filter(move |topic| {
            presentation.show_excluded
                || topic.qualification.as_ref().is_none_or(|qualification| {
                    matches!(qualification.status, QualificationStatus::Qualified)
                })
        })
    }
}

fn blank(text: &str) -> bool {
    text.chars().all(super::prepare::python::space)
}

fn label<'a>(topic: &'a Topic, presentation: &'a AnalysisPresentation) -> &'a str {
    topic
        .signature
        .as_ref()
        .and_then(|signature| {
            presentation
                .labels
                .iter()
                .find(|entry| entry.signature == *signature)
        })
        .map_or(topic.label.as_str(), |entry| entry.label.as_str())
}

#[cfg(test)]
pub(super) fn visible_topics(
    result: &AnalysisResult,
    presentation: &AnalysisPresentation,
    work: &Work<'_>,
) -> Result<Vec<Topic>> {
    let view = View::new(result, work)?;
    let presentation = view.presentation(Some(presentation), work)?;
    bounds::rows(&view, view.topics.len(), 0, &presentation, work)?;
    let mut topics = Vec::new();
    for topic in view.visible(&presentation) {
        work.check()?;
        let mut copy = topic.clone();
        label(topic, &presentation).clone_into(&mut copy.label);
        topics.push(copy);
    }
    Ok(topics)
}

#[cfg(test)]
pub(super) fn table(
    result: &AnalysisResult,
    presentation: Option<&AnalysisPresentation>,
    work: &Work<'_>,
) -> Result<ResultSet> {
    let view = View::new(result, work)?;
    let presentation = view.presentation(presentation, work)?;
    charts::table(&view, &presentation, work)
}

#[cfg(test)]
pub(super) fn wordcloud(
    result: &AnalysisResult,
    topic_id: &str,
    presentation: Option<&AnalysisPresentation>,
    work: &Work<'_>,
) -> Result<ResultSet> {
    let view = View::new(result, work)?;
    let presentation = view.presentation(presentation, work)?;
    charts::wordcloud(&view, topic_id, &presentation, work)
}

#[cfg(test)]
pub(super) fn timeline(
    result: &AnalysisResult,
    interval: &TimelineInterval,
    presentation: Option<&AnalysisPresentation>,
    work: &Work<'_>,
) -> Result<ResultSet> {
    let view = View::new(result, work)?;
    let presentation = view.presentation(presentation, work)?;
    timeline::table(&view, interval, &presentation, work)
}

pub(super) fn with_presentation(
    result: &AnalysisResult,
    presentation: Option<&AnalysisPresentation>,
    work: &Work<'_>,
) -> Result<AnalysisResult> {
    let view = View::new(result, work)?;
    let presentation = view.presentation(presentation, work)?;
    bounds::combined(&view, &presentation, work)?;
    let mut charts = BTreeMap::new();
    charts.insert(
        "summary".to_owned(),
        charts::table(&view, &presentation, work)?,
    );
    charts.insert(
        "timeline".to_owned(),
        timeline::table(&view, &TimelineInterval::Week, &presentation, work)?,
    );
    for topic in view.topics.iter().filter(|topic| !topic.terms.is_empty()) {
        work.check()?;
        charts.insert(
            format!("wordcloud:{}", topic.id),
            charts::wordcloud(&view, &topic.id, &presentation, work)?,
        );
    }
    let phase_data = if let Some(options) = &view.provenance.request.timeline {
        let retained = bounds::retained(&charts, work)?;
        let (data, chart) = phases::build(&view, options, &presentation, retained, work)?;
        charts.insert("phases".to_owned(), chart);
        Some(Box::new(data))
    } else {
        None
    };
    let mut copy = result.clone();
    if let AnalysisResult::Topics {
        charts: target,
        phases,
        ..
    } = &mut copy
    {
        *target = charts;
        *phases = phase_data;
    }
    bounds::response(
        &copy,
        view.provenance.request.limits.max_response_bytes,
        work,
    )?;
    Ok(copy)
}

/// Derived phase data and its chart. Standalone legacy member-envelope wiring
/// remains the service adapter's responsibility; original members are unchanged.
#[cfg(test)]
pub(super) fn project_timeline(
    result: &AnalysisResult,
    options: &mash_protocol::insights::analysis::TimelineOptions,
    presentation: Option<&AnalysisPresentation>,
    work: &Work<'_>,
) -> Result<(
    mash_protocol::insights::analysis::ProjectTimeline,
    ResultSet,
)> {
    let view = View::new(result, work)?;
    let presentation = view.presentation(presentation, work)?;
    phases::build(&view, options, &presentation, 0, work)
}

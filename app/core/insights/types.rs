pub use crate::analytics::{
    Catalog, Column, Limits, Provenance as QueryProvenance, Scalar, Schema, Table,
};

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde skip predicates receive references"
)]
pub(super) fn is_zero(value: &u64) -> bool {
    *value == 0
}
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum Request {
    Catalog {
        nodes: Option<Vec<String>>,
    },
    Source {
        nodes: Option<Vec<String>>,
        selection: Option<Box<crate::analytics::Selection>>,
    },
    Revision {
        nodes: Option<Vec<String>>,
    },
    Analysis(Box<super::analysis::Query>),
    Embeddings(super::embeddings::Input),
    Status,
    Schema,
    Query(Box<Query>),
    BuilderCatalog,
    BuilderInspect(Box<crate::analytics::builder::Request>),
    BuilderQuery(Box<super::builder::Query>),
    Report {
        nodes: Option<Vec<String>>,
        request: super::reports::Action,
    },
    ReflectionSave(Box<super::reflection::Save>),
    Document(super::documents::Action),
    DocumentRead(Box<super::documents::PreparedDocument>),
    DocumentLookup(Box<super::document_lookups::Request>),
    DocumentChart(Box<super::document_charts::Request>),
    DocumentSection(Box<super::document_sections::Write>),
    /// A period's candidate prompts for a decision service.
    ReflectionPrompts(Box<super::reflection::Prompts>),
    /// A period's facts with a decision service's scores, kept with them.
    ReflectionScored(Box<super::reflection::Scored>),
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum Response {
    Catalog(Catalog),
    Source(Box<crate::analytics::Dataset>),
    Revision(crate::analytics::Revision),
    Analysis(Box<super::analysis::Result>),
    Embeddings(super::embeddings::Batch),
    Status(Status),
    Schema(Schema),
    Query(Box<ResultSet>),
    BuilderCatalog(crate::analytics::builder::Catalog),
    BuilderInspect(Box<crate::analytics::builder::Inspection>),
    BuilderQuery(Box<super::builder::Response>),
    Report(Box<super::reports::Reports>),
    Document(Box<super::documents::Documents>),
    DocumentRead(Box<super::document_sections::Page>),
    DocumentLookup(Box<super::document_lookups::Result>),
    DocumentChart(Box<super::reports::ReportResult>),
    DocumentSection(Box<super::document_sections::SectionResult>),
    Reflection(Box<super::reflection::Reflection>),
    ReflectionPrompts(Box<super::reflection::Candidates>),
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Query {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<crate::analytics::QueryScope>,
    pub sql: String,
    #[serde(default)]
    pub parameters: BTreeMap<String, Scalar>,
    #[serde(default)]
    pub limits: Limits,
    pub chart: Option<Chart>,
}

/// Renderer-neutral chart hint: which result columns to draw and how.
///
/// Mash returns the data and this hint; each surface draws it with its own
/// tools. Columns name the result's columns. Draw rows in their returned
/// order (the query's ORDER BY is the sort), except a heatmap's numeric and
/// date axes, which ascend. Stacked kinds stack the y values of each color
/// group from zero. `x_title` and `y_title` name the axes and carry units,
/// for example "Seconds".
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Chart {
    /// Chart kind. A heatmap draws one cell per row at x and y, shaded by
    /// the numeric color column.
    #[serde(rename = "type")]
    pub kind: ChartKind,
    /// Column for the categories or positions along the horizontal axis.
    pub x: String,
    /// Column for the measured value; a heatmap's vertical category.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<String>,
    /// Range bars only: column for each bar's end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 256))]
    pub x_end: Option<String>,
    /// Column that splits rows into series (one colour each); a heatmap's cell value.
    pub color: Option<String>,
    /// Series in colour order; series outside it follow.
    pub color_domain: Option<Vec<String>>,
    /// Suggested chart title.
    pub title: Option<String>,
    /// Scatter only: column whose values each get their own panel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 256))]
    pub facet: Option<String>,
    /// Scatter only: draw color groups as regions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<ChartLayout>,
    /// Bar kinds only: horizontal puts categories on the vertical axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<ChartOrientation>,
    /// Columns to show when pointing at a mark.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 32))]
    pub tooltip: Option<Vec<String>>,
    /// Histograms only: increasing bin edges over the numeric x column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 2, max = 201))]
    pub bins: Option<Vec<f64>>,
    /// Histograms only: add underflow and overflow bins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow: Option<bool>,
    /// Histograms only: show shares within each color group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize: Option<ChartNormalization>,
    /// Horizontal axis title, with its unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 256))]
    pub x_title: Option<String>,
    /// Vertical axis title, with its unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 256))]
    pub y_title: Option<String>,
}

impl Chart {
    pub(super) fn validate(&self) -> Result<(), crate::AppError> {
        self.validate_distribution()?;
        if matches!(self.kind, ChartKind::RangeBar) != self.x_end.is_some()
            || self
                .x_end
                .as_ref()
                .is_some_and(|column| column.trim().is_empty() || column.chars().count() > 256)
        {
            return Err(crate::AppError::usage(
                "range bars require an end column of 1–256 characters",
            ));
        }
        if self.layout.is_some()
            && (!matches!(self.kind, ChartKind::Scatter)
                || self.color.is_none()
                || self.facet.is_some())
        {
            return Err(crate::AppError::usage(
                "regions layout requires a scatter chart, a color column and no facet",
            ));
        }
        if self.facet.as_ref().is_some_and(|facet| {
            facet.is_empty()
                || facet.chars().count() > 256
                || !matches!(self.kind, ChartKind::Scatter)
        }) {
            return Err(crate::AppError::usage(
                "chart facets require a scatter chart and a column name of 1–256 characters",
            ));
        }
        Ok(())
    }

    fn validate_distribution(&self) -> Result<(), crate::AppError> {
        if matches!(self.kind, ChartKind::Histogram) {
            if self.y.is_some()
                || self.tooltip.is_some()
                || self.bins.as_ref().is_none_or(|bins| {
                    !(2..=201).contains(&bins.len())
                        || bins.iter().any(|edge| !edge.is_finite())
                        || bins.windows(2).any(|pair| pair[0] >= pair[1])
                })
            {
                return Err(crate::AppError::usage(
                    "histograms require increasing finite bin edges and no y or custom tooltip",
                ));
            }
        } else if self.y.is_none()
            || self.bins.is_some()
            || self.overflow == Some(true)
            || self.normalize.is_some()
        {
            return Err(crate::AppError::usage(
                "this chart requires y and does not accept histogram options",
            ));
        }
        if matches!(self.orientation, Some(ChartOrientation::Horizontal))
            && !matches!(self.kind, ChartKind::Bar | ChartKind::StackedBar)
        {
            return Err(crate::AppError::usage(
                "horizontal orientation requires a bar chart",
            ));
        }
        if self
            .tooltip
            .as_ref()
            .is_some_and(|fields| fields.len() > 32)
            || self
                .x_title
                .as_ref()
                .is_some_and(|title| title.chars().count() > 256)
            || self
                .y_title
                .as_ref()
                .is_some_and(|title| title.chars().count() > 256)
        {
            return Err(crate::AppError::usage(
                "chart labels or tooltips exceed their limits",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChartOrientation {
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChartNormalization {
    WithinColor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChartLayout {
    Regions,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChartKind {
    StackedArea,
    Bar,
    Line,
    Scatter,
    Heatmap,
    StackedBar,
    Wordcloud,
    RangeBar,
    Pie,
    Donut,
    Histogram,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Status {
    pub available: bool,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResultSet {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Scalar>>,
    pub truncated: bool,
    pub provenance: Provenance,
    pub visualization: Option<Chart>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(untagged)]
pub enum Provenance {
    Query(Box<QueryProvenance>),
    Analysis(Box<super::analysis::Provenance>),
}

#[derive(Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub(super) enum ProcessRequest {
    DocumentLookup {
        #[serde(flatten)]
        input: super::document_sections::Input,
        lookup: super::document_lookups::Lookup,
        expected_source_revision: String,
        expected_history_fingerprint: String,
    },
    DocumentRead {
        #[serde(flatten)]
        input: super::document_sections::Input,
    },
    DocumentSection {
        #[serde(flatten)]
        input: super::document_sections::Input,
        kind: super::documents::ReportSectionKind,
        draft: super::document_sections::Draft,
        model: String,
        expected_history_fingerprint: String,
        expected_source_revision: String,
        expected_memory_fingerprint: Option<String>,
    },
    Document {
        request: super::documents::Action,
    },
    Analysis {
        dataset: crate::analytics::Dataset,
        request: super::analysis::Options,
        embedding_batch: Option<super::embeddings::Batch>,
    },
    Chart {
        result: ResultSet,
        chart: Chart,
        limits: Limits,
    },
    Report {
        dataset: Option<crate::analytics::Dataset>,
        query_result: Option<Box<ResultSet>>,
        request: super::reports::Action,
        embedding_batch: Option<super::embeddings::Batch>,
        resolved_analysis: Option<super::analysis::Options>,
        resolved_query: Option<Box<Query>>,
        resolved_revision: Option<u64>,
    },
    ReportInspect {
        request: super::reports::Action,
    },
    Reflection {
        #[serde(skip_serializing_if = "Option::is_none")]
        scope: Option<super::documents::Scope>,
        dataset: crate::analytics::Dataset,
        period: super::reflection::Period,
        nodes: Option<Vec<String>>,
        interruptions: Option<Vec<super::reflection::InterruptedChat>>,
        writeup: Option<Box<super::reflection::Writeup>>,
        /// Only for a runtime that answered `ReflectionFacts`: older ones
        /// refuse a field they do not know.
        #[serde(skip_serializing_if = "Option::is_none")]
        fingerprint: Option<String>,
        /// Only when a decision service scored the period, for the same reason.
        #[serde(skip_serializing_if = "Option::is_none")]
        pushback: Option<Box<super::reflection::Pushback>>,
        /// Only when the service read the period's memory: a service with
        /// the memory views runs a runtime that knows the field.
        #[serde(skip_serializing_if = "Option::is_none")]
        memory: Option<super::reflection::MemoryRows>,
    },
    ReflectionPrompts {
        #[serde(skip_serializing_if = "Option::is_none")]
        scope: Option<super::documents::Scope>,
        dataset: crate::analytics::Dataset,
        period: super::reflection::Period,
        limit: u32,
        /// Each only when set: older runtimes refuse fields they do not know.
        #[serde(skip_serializing_if = "Option::is_none")]
        nodes: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        scorer: Option<String>,
    },
    ReflectionFacts {
        #[serde(skip_serializing_if = "Option::is_none")]
        scope: Option<super::documents::Scope>,
        period: super::reflection::Period,
        nodes: Option<Vec<String>>,
        fingerprint: String,
    },
    /// Rung 2 of a question: phrases grouped, or ordered steps found.
    QuestionPatterns(crate::core::questions::patterns::Input),
    /// The answers a person kept to their own report questions.
    QuestionAnswers {
        request: crate::core::questions::saved::Action,
    },
    ReflectionForget {
        /// Each only when it names something: a runtime from before records
        /// were named refuses the field it does not know.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        chat_ids: Vec<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        record_ids: Vec<String>,
    },
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum ProcessResponse<T> {
    Success { ok: bool, result: T },
    Failure { ok: bool, error: ProcessError },
}

#[derive(Deserialize)]
pub(super) struct ProcessError {
    pub code: String,
    pub message: String,
}

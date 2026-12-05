use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub enum Request {
    Catalog(Scope),
    Analysis(super::analysis::Query),
    Embeddings(super::embeddings::Input),
    Status,
    Schema,
    Query(Query),
    Report {
        scope: Scope,
        request: super::reports::Action,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum Response {
    Catalog(Catalog),
    Analysis(Box<super::analysis::Result>),
    Embeddings(super::embeddings::Batch),
    Status(Status),
    Schema(Schema),
    Query(Box<ResultSet>),
    Report(Box<super::reports::Reports>),
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub sources: Vec<crate::analytics::Source>,
    pub chats: Vec<crate::analytics::Chat>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Query {
    #[serde(default, skip_serializing)]
    pub scope: Scope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<crate::analytics::SnapshotScope>,
    pub sql: String,
    #[serde(default)]
    pub parameters: BTreeMap<String, Scalar>,
    #[serde(default)]
    pub limits: Limits,
    pub chart: Option<Chart>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Scalar {
    Null,
    Boolean(bool),
    Integer(i64),
    Number(f64),
    Text(String),
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub max_rows: u32,
    pub max_bytes: u32,
    pub timeout_ms: u32,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_rows: 1000,
            max_bytes: 1_000_000,
            timeout_ms: 10_000,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Chart {
    #[serde(rename = "type")]
    pub kind: ChartKind,
    pub x: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 256))]
    pub x_end: Option<String>,
    pub color: Option<String>,
    pub color_domain: Option<Vec<String>>,
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 256))]
    pub facet: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<ChartLayout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<ChartOrientation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 32))]
    pub tooltip: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 2, max = 201))]
    pub bins: Option<Vec<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize: Option<ChartNormalization>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 256))]
    pub x_title: Option<String>,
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
    pub default_scope: Scope,
    pub shared_available: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    #[default]
    Local,
    Shared,
}
impl Scope {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Shared => "shared",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Schema {
    pub format_version: u32,
    pub tables: Vec<Table>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Table {
    pub name: String,
    pub description: String,
    pub columns: Vec<Column>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vega_lite: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vega: Option<serde_json::Map<String, serde_json::Value>>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(untagged)]
pub enum Provenance {
    Query(Box<QueryProvenance>),
    Analysis(Box<super::analysis::Provenance>),
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QueryProvenance {
    pub snapshot_id: String,
    pub sources: Vec<crate::analytics::Source>,
    pub sql: String,
    pub parameters: BTreeMap<String, Scalar>,
    pub executed_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<crate::analytics::SnapshotScope>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub excluded_undated_messages: u64,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde skip predicates receive references"
)]
pub(super) fn is_zero(value: &u64) -> bool {
    *value == 0
}

#[derive(Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub(super) enum ProcessRequest {
    Analysis {
        snapshot: crate::analytics::Snapshot,
        request: super::analysis::Options,
        embedding_batch: Option<super::embeddings::Batch>,
    },
    Schema,
    Query {
        snapshot: crate::analytics::Snapshot,
        #[serde(flatten)]
        query: Query,
    },
    Plan {
        sql: String,
        parameters: BTreeMap<String, Scalar>,
        selection: Option<crate::analytics::SnapshotScope>,
        limits: Limits,
    },
    Report {
        snapshot: Option<crate::analytics::Snapshot>,
        request: super::reports::Action,
        embedding_batch: Option<super::embeddings::Batch>,
        resolved_analysis: Option<super::analysis::Options>,
        resolved_revision: Option<u64>,
    },
    ReportInspect {
        request: super::reports::Action,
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

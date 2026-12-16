use super::super::{Limits, Query, QueryScope, Scalar};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "AnalyticsBuilderGrain")]
pub enum Grain {
    Chats,
    Messages,
    Turns,
    ToolCalls,
    Sessions,
    /// Each chat's annotations, one row per annotator, version and content.
    Annotations,
    /// The claims annotations make, one row each, citing a message.
    AnnotationFacts,
    /// Each chat's topics, one row per chat and topic at every level.
    ChatTopics,
    /// The subjects each chat's choices name, one row per chat and subject.
    ChatSubjects,
}

impl Grain {
    /// The name requests and the catalogue use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Chats => "chats",
            Self::Messages => "messages",
            Self::Turns => "turns",
            Self::ToolCalls => "tool_calls",
            Self::Sessions => "sessions",
            Self::Annotations => "annotations",
            Self::AnnotationFacts => "annotation_facts",
            Self::ChatTopics => "chat_topics",
            Self::ChatSubjects => "chat_subjects",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderRequest")]
pub struct Request {
    pub version: u32,
    #[serde(default)]
    pub nodes: Option<Vec<String>>,
    #[serde(default)]
    pub selection: Option<QueryScope>,
    #[serde(default)]
    pub limits: Limits,
    #[serde(default)]
    pub grain: Option<Grain>,
    #[serde(default)]
    pub measures: Vec<Measure>,
    #[serde(default)]
    pub aggregates: Vec<Aggregate>,
    #[serde(default)]
    pub select: Vec<String>,
    #[serde(default)]
    pub group_by: Vec<Dimension>,
    #[serde(default)]
    pub filter: Option<Filter>,
    #[serde(default)]
    pub having: Option<Filter>,
    #[serde(default)]
    pub calculations: Vec<Calculation>,
    #[serde(default)]
    pub order_by: Vec<Order>,
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub session: Option<Session>,
    #[serde(default)]
    pub evidence: Option<Evidence>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderMeasure")]
pub struct Measure {
    pub name: String,
    #[serde(default)]
    pub alias: Option<String>,
    #[serde(default)]
    pub filter: Option<Filter>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "AnalyticsBuilderAggregateOp")]
pub enum AggregateOp {
    Count,
    CountDistinct,
    Sum,
    Mean,
    Min,
    Max,
    Percentile,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderAggregate")]
pub struct Aggregate {
    pub op: AggregateOp,
    #[serde(default)]
    pub field: Option<String>,
    pub alias: String,
    #[serde(default)]
    pub percentile: Option<f64>,
    #[serde(default)]
    pub filter: Option<Filter>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(untagged)]
#[schemars(rename = "AnalyticsBuilderDimension")]
pub enum Dimension {
    Field(String),
    Computed(ComputedDimension),
}

/// Read by shape so that a mistake inside a computed dimension is reported
/// as that mistake instead of "matched no variant".
impl<'de> Deserialize<'de> for Dimension {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::String(field) => Ok(Self::Field(field)),
            value @ serde_json::Value::Object(_) => ComputedDimension::deserialize(value)
                .map(Self::Computed)
                .map_err(D::Error::custom),
            _ => Err(D::Error::custom(
                "a dimension is a field name or an object whose kind is time or duration",
            )),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderComputedDimension")]
pub enum ComputedDimension {
    Time {
        field: String,
        bucket: TimeBucket,
        timezone: String,
        alias: String,
    },
    Duration {
        field: String,
        boundaries: Vec<i32>,
        alias: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "AnalyticsBuilderTimeBucket")]
pub enum TimeBucket {
    Day,
    Week,
    Month,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderFilter")]
pub enum Filter {
    Eq {
        field: String,
        value: Scalar,
    },
    Ne {
        field: String,
        value: Scalar,
    },
    Lt {
        field: String,
        value: Scalar,
    },
    Lte {
        field: String,
        value: Scalar,
    },
    Gt {
        field: String,
        value: Scalar,
    },
    Gte {
        field: String,
        value: Scalar,
    },
    In {
        field: String,
        values: Vec<Scalar>,
    },
    NotIn {
        field: String,
        values: Vec<Scalar>,
    },
    IsNull {
        field: String,
    },
    IsNotNull {
        field: String,
    },
    Contains {
        field: String,
        value: String,
        #[serde(default)]
        case_sensitive: bool,
    },
    And {
        filters: Vec<Self>,
    },
    Or {
        filters: Vec<Self>,
    },
    Not {
        filter: Box<Self>,
    },
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderCalculation")]
pub struct Calculation {
    pub alias: String,
    pub expression: Arithmetic,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderArithmetic")]
pub enum Arithmetic {
    Alias { name: String },
    Total { name: String },
    Literal { value: Scalar },
    Add { left: Box<Self>, right: Box<Self> },
    Subtract { left: Box<Self>, right: Box<Self> },
    Multiply { left: Box<Self>, right: Box<Self> },
    Divide { left: Box<Self>, right: Box<Self> },
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderOrder")]
pub struct Order {
    pub field: String,
    #[serde(default)]
    pub direction: Direction,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "AnalyticsBuilderDirection")]
pub enum Direction {
    #[default]
    Asc,
    Desc,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderSession")]
pub struct Session {
    pub idle_minutes: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderEvidence")]
pub struct Evidence {
    #[serde(default = "evidence_limit")]
    pub limit: u32,
    #[serde(default)]
    pub measures: Vec<String>,
}

fn evidence_limit() -> u32 {
    100
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderAdvice")]
pub struct Advice {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderResolvedMeasure")]
pub struct ResolvedMeasure {
    pub name: Option<String>,
    pub alias: String,
    pub unit: String,
    pub description: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderInspection")]
pub struct Inspection {
    pub version: u32,
    pub query: Query,
    pub grain: Grain,
    pub measures: Vec<ResolvedMeasure>,
    pub advice: Vec<Advice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "AnalyticsBuilderFieldKind")]
pub enum FieldKind {
    Text,
    Boolean,
    Integer,
    Number,
    Timestamp,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderFieldDefinition")]
pub struct FieldDefinition {
    pub name: String,
    pub kind: FieldKind,
    pub grains: Vec<Grain>,
    pub unit: String,
    pub description: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderMeasureDefinition")]
pub struct MeasureDefinition {
    pub name: String,
    pub grain: Grain,
    pub unit: String,
    pub description: String,
    pub missing_data: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderCatalog")]
pub struct Catalog {
    pub version: u32,
    pub grains: Vec<Grain>,
    pub fields: Vec<FieldDefinition>,
    pub measures: Vec<MeasureDefinition>,
    pub aggregate_ops: Vec<AggregateOp>,
    pub filter_ops: Vec<String>,
    pub time_buckets: Vec<TimeBucket>,
    pub advice: Vec<Advice>,
    pub examples: Vec<Example>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnalyticsBuilderExample")]
pub struct Example {
    pub question: String,
    pub request: Request,
}

impl Default for Request {
    fn default() -> Self {
        Self {
            version: 1,
            nodes: None,
            selection: None,
            limits: Limits::default(),
            grain: None,
            measures: Vec::new(),
            aggregates: Vec::new(),
            select: Vec::new(),
            group_by: Vec::new(),
            filter: None,
            having: None,
            calculations: Vec::new(),
            order_by: Vec::new(),
            limit: None,
            session: None,
            evidence: None,
        }
    }
}

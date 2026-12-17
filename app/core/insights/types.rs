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

pub use mash_protocol::insights::{
    Chart, ChartKind, ChartLayout, ChartNormalization, ChartOrientation,
};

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
        question_periods: bool,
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
    /// Reusable question wording, without execution instructions.
    SavedQuestions {
        request: crate::core::saved_questions::Action,
    },
    ReflectionForget(mash_protocol::insights::forget::Request),
}

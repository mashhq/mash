//! One direct read per tool call. Scope belongs to the report, never the model.
use super::types::Finding;
use crate::AppError;
use mash_app::{
    analytics::{QueryScope, Scalar},
    config::ResolvedConfig,
    core::evidence,
};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Lookup {
    Search {
        query: String,
    },
    ReadChat(evidence::dialogue::Read),
    Evidence {
        lookup: evidence::Lookup,
    },
    Query {
        sql: String,
        parameters: BTreeMap<String, Scalar>,
    },
}

pub(super) struct Scope<'a> {
    pub configuration: &'a ResolvedConfig,
    pub nodes: Option<Vec<String>>,
    pub selection: QueryScope,
    pub time_zone: String,
}

pub(super) async fn run(scope: &Scope<'_>, lookup: Lookup) -> Result<Finding, AppError> {
    match lookup {
        Lookup::Search { query } => evidence::search::run(
            scope.configuration,
            scope.nodes.clone(),
            scope.selection.clone(),
            &query,
        )
        .await
        .map(Finding::Evidence),
        Lookup::ReadChat(request) => evidence::dialogue::read(
            scope.configuration,
            scope.nodes.clone(),
            scope.selection.clone(),
            request,
        )
        .await
        .map(|page| Finding::Dialogue(Box::new(page))),
        Lookup::Evidence { lookup } => evidence::lookup(
            scope.configuration,
            evidence::Request {
                nodes: scope.nodes.clone(),
                scope: scope.selection.clone(),
                time_zone: Some(scope.time_zone.clone()),
                lookup,
            },
        )
        .await
        .map(Finding::Evidence),
        Lookup::Query { sql, parameters } => evidence::query(
            scope.configuration,
            scope.nodes.clone(),
            scope.selection.clone(),
            sql,
            parameters,
        )
        .await
        .map(|rows| Finding::Query(Box::new(rows))),
    }
}

pub(super) fn definition() -> Result<mash_app::model::Tool, AppError> {
    Ok(mash_app::model::Tool {
        r#type: "function",
        function: mash_app::model::Definition {
            name: "lookup".into(),
            description: "Read evidence inside the report's fixed scope. Search finds a ranked sample; read_chat pages canonical dialogue; evidence reads stored notes or counts; query runs a bounded read-only SQL SELECT with named $parameters against the supplied analytical schema. Independent calls may be requested together.".into(),
            parameters: serde_json::to_value(mash_app::model::schema::strict_for::<Lookup>())
                .map_err(|_| AppError::internal("Encode question lookup schema."))?,
        },
    })
}

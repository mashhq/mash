//! Read-only history search and its query parameters: the full search, and
//! the live one the search box runs while the reader types.
use std::sync::Arc;

use aide::axum::ApiRouter;
use axum::{extract::State, response::Response};

use super::{Dash, Operation, Request, core, json_result};

use mash_model::AppError;

#[derive(serde::Deserialize, Default, schemars::JsonSchema)]
#[serde(default)]
pub(super) struct SearchParams {
    pub(super) q: String,
    /// Comma-separated provider names, such as `claude-code,codex`.
    pub(super) provider: String,
    /// Comma-separated agent choices: provider names or `custom:EXPORTER`.
    pub(super) agent: String,
    /// Comma-separated machine (node) IDs.
    pub(super) machine: String,
    /// Comma-separated projects: each a project's key or name, with every
    /// address and folder it is known by, or an absolute folder for exactly
    /// that working directory.
    pub(super) project: String,
    pub(super) days: Option<u32>,
    /// Search intent override. Omission uses the machine's configured default.
    pub(super) intent: Option<crate::views::exact::Intent>,
    pub(super) offset: usize,
    /// Maximum results for this page. Omission uses ten.
    pub(super) limit: Option<usize>,
    /// relevance (default) or recent: newest first within each page of matching chats.
    pub(super) sort: crate::search_filter::Sort,
    /// Also search chats agents started as subagents; they are left out otherwise.
    pub(super) include_subagents: bool,
}

pub(super) fn split(list: &str) -> Vec<String> {
    list.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

fn providers(list: &str) -> Result<Vec<crate::provider::Provider>, AppError> {
    split(list)
        .into_iter()
        .map(|name| {
            serde_json::from_value(serde_json::Value::String(name))
                .map_err(|_| AppError::usage("unknown provider"))
        })
        .collect()
}

/// A query searches messages; an empty one lists the matching chats, newest first.
pub(super) fn search_operation(params: SearchParams) -> Result<Operation, AppError> {
    let provider = providers(&params.provider)?;
    let agents = agent_choices(&params.agent)?;
    if params.q.trim().is_empty() {
        let input = crate::chat_catalog::Request {
            agents,
            provider,
            node: split(&params.machine),
            project: split(&params.project),
            ..Default::default()
        };
        return Ok(Operation::ListChats {
            input: Box::new(input),
            diagnostics: false,
        });
    }
    let filters = crate::search_filter::Selection {
        agents,
        provider,
        node: split(&params.machine),
        project: split(&params.project),
        days: params.days,
        sort: params.sort,
        include_subagents: params.include_subagents,
        ..Default::default()
    };
    Ok(Operation::Search {
        query: params.q,
        intent: params.intent,
        limit: Some(params.limit.unwrap_or(10)),
        offset: params.offset,
        unit: Some(crate::search_results::SearchUnit::Chats),
        fusion: crate::views::config::FusionOverrides::default(),
        ranking: None,
        vector_search: None,
        diagnostics: false,
        filters: Box::new(filters),
    })
}

fn agent_choices(list: &str) -> Result<Option<crate::search_filter::Agents>, AppError> {
    let values = split(list);
    if values.is_empty() {
        return Ok(None);
    }
    let mut agents = crate::search_filter::Agents::default();
    for value in values {
        if let Some(name) = value.strip_prefix("custom:") {
            agents.exporters.push(name.to_owned());
        } else {
            agents.providers.push(value.parse()?);
        }
    }
    agents.validate()?;
    Ok(Some(agents))
}

async fn search(
    State(state): State<Arc<Dash>>,
    axum::extract::Query(params): axum::extract::Query<SearchParams>,
) -> Response {
    match search_operation(params) {
        Ok(operation) => json_result(
            core::execute_with_model_limit(
                Request {
                    paths: state.paths.clone(),
                    operation,
                },
                &state.model_work,
            )
            .await,
        ),
        Err(error) => json_result(Err(error)),
    }
}

/// The search routes.
pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    use super::contract::reads;
    use aide::axum::routing::get_with;
    router.api_route(
        "/api/search",
        get_with(
            search,
            reads::<core::SearchResponse>("/api/search", "Chats that match a question."),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_choices_keep_native_and_exported_alternatives_before_search_and_paging() {
        for query in ["", "hello"] {
            let operation = search_operation(SearchParams {
                q: query.into(),
                agent: "codex,custom:reference".into(),
                ..Default::default()
            })
            .unwrap();
            let choices = match operation {
                Operation::ListChats { input, .. } => input.agents.unwrap(),
                Operation::Search { filters, .. } => filters.agents.unwrap(),
                _ => panic!("expected a history read"),
            };
            assert!(choices.matches(crate::provider::Provider::Codex, "native"));
            assert!(choices.matches(crate::provider::Provider::Custom, "custom:reference:chat"));
            assert!(!choices.matches(crate::provider::Provider::Custom, "custom:other:chat"));
        }
        assert!(
            search_operation(SearchParams {
                agent: "custom:../other".into(),
                ..Default::default()
            })
            .is_err()
        );
    }
}

//! Full report definitions, kept by the same runtime as their derived results.
#[cfg(test)]
use super::reflection;
use super::{runtime, types::ProcessRequest};
use crate::{AppError, config::ResolvedConfig};
pub use mash_protocol::insights::documents::*;

pub(super) async fn run(
    configuration: &ResolvedConfig,
    request: Action,
) -> Result<Documents, AppError> {
    runtime::invoke(
        configuration,
        ProcessRequest::Document {
            request,
            question_periods: true,
        },
        30_000,
    )
    .await
}

#[cfg(test)]
#[path = "documents/retired_tests.rs"]
mod retired_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn period() -> reflection::Period {
        reflection::Period {
            start: "2026-11-01T00:00:00-04:00".into(),
            end: "2026-12-01T00:00:00-05:00".into(),
            time_zone: "America/New_York".into(),
        }
    }

    #[test]
    fn report_scope_keeps_every_filter_at_the_query_boundary() {
        let scope: Scope = serde_json::from_value(serde_json::json!({
            "nodes": ["daikon"], "projects": ["mash"], "agents": ["codex"],
            "exporters": ["hermes-engineer"], "sources": ["source-a"],
        }))
        .unwrap();
        let query = serde_json::to_value(scope.query_scope(&period()).unwrap()).unwrap();
        assert_eq!(query["projects"], serde_json::json!(["mash"]));
        assert_eq!(query["agents"], serde_json::json!(["codex"]));
        assert_eq!(query["exporters"], serde_json::json!(["hermes-engineer"]));
        assert_eq!(query["sources"], serde_json::json!(["source-a"]));
        assert_eq!(query["exclude_subagents"], true);
        assert_eq!(query["start"], 1_793_505_600_000_i64);
        assert_eq!(query["end"], 1_796_101_200_000_i64);
        assert_eq!(scope.nodes, Some(vec!["daikon".to_owned()]));
    }

    #[test]
    fn default_report_memory_does_not_require_a_saving_chat_in_the_period() {
        let scope = Scope {
            nodes: Some(vec!["daikon".into()]),
            ..Scope::default()
        };
        assert!(scope.memory_scope(&period()).unwrap().is_none());
    }

    #[test]
    fn empty_report_filters_are_not_all_history() {
        for field in ["nodes", "projects", "agents", "exporters", "sources"] {
            let scope: Scope = serde_json::from_value(serde_json::json!({field: []})).unwrap();
            assert!(scope.query_scope(&period()).is_err(), "{field}");
        }
    }
}

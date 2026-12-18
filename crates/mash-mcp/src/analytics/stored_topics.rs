//! Explicit stored reads coexist with the unchanged legacy request decoder.
use super::{core, schemars};
use serde::Deserialize;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
#[schemars(extend("type" = "object"))]
pub(super) enum Analyze {
    Stored(Box<StoredQuery>),
    Legacy(Box<core::insights::analysis::Query>),
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct StoredQuery {
    nodes: Option<Vec<String>>,
    request: StoredRequest,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct StoredRequest {
    action: Action,
    #[serde(default)]
    selection: mash_app::analytics::QueryScope,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Action {
    StoredTopics,
}

impl Analyze {
    pub(super) fn into_request(self) -> core::insights::Request {
        match self {
            Self::Stored(query) => {
                let Action::StoredTopics = query.request.action;
                core::insights::Request::StoredTopics(Box::new(
                    core::insights::stored_topics::Query {
                        nodes: query.nodes,
                        selection: query.request.selection,
                    },
                ))
            }
            Self::Legacy(query) => core::insights::Request::Analysis(query),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_topics_mcp_request_is_explicit_and_legacy_defaults_remain_legacy() {
        let input: Analyze = serde_json::from_str(
            r#"{"request":{"action":"stored_topics","selection":{"start":0,"end":1000}}}"#,
        )
        .unwrap();
        let core::insights::Request::StoredTopics(query) = input.into_request() else {
            panic!("stored read")
        };
        assert_eq!(query.selection.start, Some(0));
        let legacy: Analyze = serde_json::from_str(r#"{"request":{"action":"topics"}}"#).unwrap();
        let core::insights::Request::Analysis(query) = legacy.into_request() else {
            panic!("legacy fit")
        };
        assert_eq!(
            query.request.controls.topic_algorithm,
            core::insights::analysis::TopicAlgorithm::Nmf
        );
        assert!(
            serde_json::from_str::<Analyze>(
                r#"{"request":{"action":"stored_topics","topic_count":8}}"#
            )
            .is_err()
        );
    }
}

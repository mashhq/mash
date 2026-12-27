//! Explicit timeline reads coexist with the unchanged legacy request decoder.
use super::{core, schemars};
use serde::Deserialize;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
#[schemars(extend("type" = "object"))]
pub(super) enum Analyze {
    Timeline(TimelineQuery),
    Legacy(Box<core::insights::analysis::Query>),
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct TimelineQuery {
    nodes: Option<Vec<String>>,
    request: TimelineRequest,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
enum TimelineRequest {
    ProjectTimeline(core::history_evidence::project_tools::Timeline),
}

impl Analyze {
    pub(super) fn operation(self) -> crate::Operation {
        match self {
            Self::Timeline(query) => {
                let TimelineRequest::ProjectTimeline(input) = query.request;
                let request = core::history_evidence::project_tools::Request::Timeline {
                    input,
                    nodes: query.nodes,
                };
                crate::Operation::HistoryEvidence(core::history_evidence::Request::Project(request))
            }
            Self::Legacy(query) => {
                crate::Operation::Analytics(core::insights::Request::Analysis(query))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_and_legacy_requests_decode_and_stored_topics_is_refused() {
        let legacy: Analyze = serde_json::from_str(r#"{"request":{"action":"topics"}}"#).unwrap();
        let crate::Operation::Analytics(core::insights::Request::Analysis(query)) =
            legacy.operation()
        else {
            panic!("legacy fit")
        };
        assert_eq!(
            query.request.controls.topic_algorithm,
            core::insights::analysis::TopicAlgorithm::Nmf
        );
        assert!(
            serde_json::from_str::<Analyze>(
                r#"{"request":{"action":"stored_topics","selection":{"start":0,"end":1000}}}"#
            )
            .is_err()
        );
    }
}

//! Old planner clients get upgrade guidance even when no Python runtime exists.
use super::{post, protocols};
use crate::insights::http_tests::{Probe, app, serve};
use serde_json::json;

#[tokio::test]
async fn native_retired_question_operations_discard_old_plans_for_both_clients() {
    let server = serve(app(None), Probe::default()).await;
    for protocol in protocols() {
        for operation in ["question_methods", "question_patterns"] {
            let result = post(
                &server,
                "fixture-token",
                protocol,
                json!({"operation":operation,"request":{"steps":[
                    {"tool":"query_analytics","arguments":{"sql":"SELECT 1"}}
                ]},"obsolete":true}),
            )
            .await;
            assert_eq!(result["ok"], false, "{result}");
            assert_eq!(result["error"]["code"], "upgrade_required", "{result}");
            assert!(
                result["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("Your saved questions have not been changed.")
            );
        }
    }
}

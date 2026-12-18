//! Retired fits are refused for both clients before history or Python is needed.
use super::*;

#[tokio::test]
async fn insights_retired_topic_models_refuse_current_and_previous_clients_without_python() {
    let server = serve(app(None), Probe::default()).await;
    for protocol in [
        mash_model::service_protocol::PROTOCOL,
        mash_model::service_protocol::OLDEST_CLIENT,
    ] {
        for algorithm in [None, Some("nmf"), Some("lda"), Some("bertopic")] {
            for focus in [false, true] {
                let mut body = serde_json::json!({"operation":"analysis","request":{"action":"topics","topic_count":2}});
                if let Some(algorithm) = algorithm {
                    body["request"]["controls"] = serde_json::json!({"topic_algorithm":algorithm});
                }
                if focus {
                    body["request"]["controls"]["focus"] =
                        serde_json::json!({"description":"synthetic focus"});
                }
                // Previous clients may provide their normalized dataset; it cannot bypass retirement.
                if protocol == mash_model::service_protocol::OLDEST_CLIENT {
                    body["dataset"] =
                        serde_json::json!({"source_revision":"historical","sources":[]});
                }
                let response = client()
                    .post(&server.url)
                    .bearer_auth("fixture-token")
                    .header(
                        mash_model::service_protocol::PROTOCOL_HEADER,
                        protocol.to_string(),
                    )
                    .json(&body)
                    .send()
                    .await
                    .unwrap();
                assert_eq!(response.status(), StatusCode::OK);
                let response: serde_json::Value = response.json().await.unwrap();
                assert_eq!(response["error"]["code"], "invalid_options", "{body}");
                assert!(
                    response["error"]["message"]
                        .as_str()
                        .unwrap()
                        .contains("retired")
                );
                assert!(response.get("result").is_none());
            }
        }
    }
}

use super::{Event, StatusCode, Value, ask_request, json, sse, tool};
use mash_protocol::shared::protocol::assistant::FINISH_HANDOFF;

fn finish(answer: &str, requests: &Value) -> String {
    let arguments = json!({"answer":answer,"gaps":[],"tool_requests":requests}).to_string();
    sse(
        &json!({"tool_calls":[tool(0,"finish",FINISH_HANDOFF,&arguments)]}),
        "tool_calls",
    )
}

fn offered() -> Value {
    json!({"tools":[{
        "name":"release_status",
        "description":"Read the release manifest.",
        "input_schema":{"type":"object","properties":{"tag":{"type":"string"}},"required":["tag"]}
    }]})
}

#[tokio::test]
async fn mashy_yields_caller_tools_and_can_answer_from_returned_evidence() {
    let (events, requests, _) = ask_request(
        json!([{"role":"user","content":"Did the 8080 decision ship?"}]),
        false,
        false,
        Some(json!({"tool_set":"releases"})),
        |turn, body| {
            assert_eq!(turn, 0);
            let tool = body["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|tool| tool["function"]["name"] == FINISH_HANDOFF)
                .unwrap();
            let choice =
                &tool["function"]["parameters"]["properties"]["tool_requests"]["items"]["oneOf"][0];
            assert_eq!(
                choice["properties"]["name"]["enum"],
                json!(["release_status"])
            );
            assert_eq!(
                choice["properties"]["arguments"]["required"],
                json!(["tag"])
            );
            (
                StatusCode::OK,
                finish(
                    "Shipment needs checking.",
                    &json!([
                        {"name":"release_status","arguments":{"tag":"v2.4"}}
                    ]),
                ),
            )
        },
    )
    .await;
    assert_eq!(requests.len(), 1);
    assert!(matches!(&events[2], Event::CallerTools { requests }
        if requests[0].id == 1 && requests[0].name == "release_status"
        && requests[0].arguments["tag"] == "v2.4"));

    let (events, _, _) = ask_request(
        json!([
            {"role":"user","content":"Did the 8080 decision ship?"},
            {"role":"assistant","content":"Shipment needs checking."},
            {"role":"user","content":"Use the manifest finding to answer."}
        ]),
        false,
        false,
        Some(json!({"tool_results":[{"id":1,"name":"release_status","status":"ok",
            "content":"Atlas release manifest: v2.4 contains the port change. <private>this was private</private>"}]})),
        |turn, body| {
            assert_eq!(turn, 0);
            let prompt = body["messages"].to_string();
            assert!(prompt.contains("Caller-supplied tool results") && prompt.contains("Atlas release manifest"));
            assert!(!prompt.contains("this was private"));
            (StatusCode::OK, finish("The caller's Atlas manifest lists the change in v2.4.", &json!([])))
        }
    ).await;
    assert!(matches!(&events[0], Event::Text { delta } if delta.contains("Atlas manifest")));
    assert_eq!(events.last(), Some(&Event::Done { partial: false }));
}

#[tokio::test]
async fn mashy_refuses_another_groups_tool_set_before_asking_the_model() {
    let directory = tempfile::tempdir().unwrap();
    let service = crate::test_support::Service::start_analytics_with_assistant(
        directory.path(),
        "http://127.0.0.1:1/v1",
    )
    .await;
    let response = crate::test_support::client()
        .post(format!("{}/v1/assistant/ask-with-tools", service.url))
        .bearer_auth(std::env::var("MASH_TEST_API_TOKEN").unwrap())
        .header("x-mash-group", &service.identity.group_id)
        .header("x-mash-node", &service.identity.node_id)
        .json(&json!({
            "question":{"ask":{"messages":[{"role":"user","content":"Did it ship?"}]}},
            "caller":{"tool_set":"private"}
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(
        response
            .text()
            .await
            .unwrap()
            .contains("unknown Mashy tool set")
    );
}

#[tokio::test]
async fn mashy_rejects_an_unoffered_caller_tool() {
    let (events, requests, _) = ask_request(
        json!([{"role":"user","content":"Did this ship?"}]),
        false,
        false,
        Some(offered()),
        |_, _| {
            (
                StatusCode::OK,
                finish("Checking.", &json!([{"name":"unoffered","arguments":{}}])),
            )
        },
    )
    .await;
    assert_eq!(requests.len(), 1);
    assert!(
        matches!(&events[..], [Event::Failed { message, .. }] if message.contains("invalid caller tool request"))
    );
}

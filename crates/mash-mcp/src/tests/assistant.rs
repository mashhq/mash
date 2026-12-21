use super::*;
use axum::{Json, Router, http::HeaderMap, routing::post};
use mash_app::shared::protocol::assistant::{Ask, caller_tools::CallerTools};

#[tokio::test]
async fn mashy_follow_up_uses_authenticated_service_and_collects_only_the_final_answer() {
    let dir = tempfile::tempdir().unwrap();
    let router = Router::new().route("/v1/assistant/ask", post(|headers: HeaderMap, Json(body): Json<serde_json::Value>| async move {
        assert_eq!(headers["x-mash-node"], "machine");
        assert_eq!(headers["x-mash-group"], "group");
        assert!(headers["authorization"].to_str().unwrap().starts_with("Bearer "));
        assert_eq!(headers["x-mash-assistant-conversation"], "follow-up-1");
        assert_eq!(headers["x-mash-assistant-handoff"], "1");
        assert_eq!(body["ask"]["open_chat"]["id"], "fixture-chat");
        assert_eq!(body["ask"]["messages"], json!([
            {"role":"user","content":"Which port?"},
            {"role":"assistant","content":"Port 8080."},
            {"role":"user","content":"Did we reverse it?"}
        ]));
        let chunks: &[&str] = &[
            ": keepalive\r\n\r\nda",
            "ta: {\"type\":\"text\",\"delta\":\"model notes\"}\n\ndata: {\"type\":\"searching\"}\n\n",
            "data: {\"type\":\"text\",\"delta\":\"[Port choice](chat:fixture-chat?message=decision).\"}\n\n",
            "data: {\"type\":\"handoff\",\"gaps\":[{\"kind\":\"clarification\",\"question\":\"Which release?\",\"why\":\"Several releases used this port.\"}]}\n\n",
            "data: {\"type\":\"done\",\"partial\":true}\n\n",
        ];
        let stream = futures_util::stream::iter(chunks.iter().copied().map(Ok::<_, std::convert::Infallible>));
        ([("content-type", "text/event-stream")], axum::body::Body::from_stream(stream))
    }));
    let fixture = service::Fixture::start(dir.path(), router, "").await;
    let ask: Ask = serde_json::from_value(json!({"open_chat":{"id":"fixture-chat"},"messages":[
        {"role":"user","content":"Which port?"},
        {"role":"assistant","content":"Port 8080."},
        {"role":"user","content":"Did we reverse it?"}
    ]}))
    .unwrap();
    let mut lookups = 0;
    let answer = core::assistant::ask(
        &fixture.mash.paths,
        ask,
        Some("follow-up-1"),
        true,
        CallerTools::default(),
        || {
            lookups += 1;
            std::future::ready(())
        },
    )
    .await
    .unwrap();
    assert_eq!(lookups, 1);
    let result = crate::assistant::result(&answer);
    assert_ne!(result.is_error, Some(true));
    let result = result.structured_content.unwrap();
    assert_eq!(
        result["answer"],
        "[Port choice](chat:fixture-chat?message=decision)."
    );
    assert_eq!(
        result["citations"],
        json!(["chat:fixture-chat?message=decision"])
    );
    assert_eq!(result["outcome"]["status"], "partial");
    assert_eq!(
        result["handoff"]["gaps"],
        json!([{"kind":"clarification", "question":"Which release?", "why":"Several releases used this port."}])
    );
}

#[tokio::test]
async fn mashy_returns_caller_tool_requests_without_executing_them() {
    let dir = tempfile::tempdir().unwrap();
    let router = Router::new().route(
        "/v1/assistant/ask-with-tools",
        post(|headers: HeaderMap, Json(body): Json<serde_json::Value>| async move {
            assert_eq!(headers["x-mash-assistant-conversation"], "release-1");
            assert_eq!(body["caller"]["tools"][0]["name"], "release_status");
            assert_eq!(body["question"]["ask"]["messages"][0]["content"], "Did it ship?");
            (
                [("content-type", "text/event-stream")],
                concat!(
                    "data: {\"type\":\"text\",\"delta\":\"I found the decision.\"}\n\n",
                    "data: {\"type\":\"caller_tools\",\"requests\":[{\"id\":1,\"name\":\"release_status\",\"arguments\":{\"tag\":\"v2.4\"}}]}\n\n",
                    "data: {\"type\":\"done\",\"partial\":false}\n\n",
                ),
            )
        }),
    );
    let fixture = service::Fixture::start(dir.path(), router, "").await;
    let ask = serde_json::from_value(json!({
        "open_chat": null, "messages":[{"role":"user","content":"Did it ship?"}]
    }))
    .unwrap();
    let caller = serde_json::from_value(json!({"tools":[{
        "name":"release_status",
        "description":"Read the release manifest.",
        "input_schema":{"type":"object","properties":{"tag":{"type":"string"}}}
    }]}))
    .unwrap();
    let answer = core::assistant::ask(
        &fixture.mash.paths,
        ask,
        Some("release-1"),
        false,
        caller,
        || std::future::ready(()),
    )
    .await
    .unwrap();
    let result = crate::assistant::result(&answer)
        .structured_content
        .unwrap();
    assert_eq!(result["outcome"]["status"], "needs_tools");
    assert_eq!(
        result["tool_requests"],
        json!([{
            "id":1, "name":"release_status", "arguments":{"tag":"v2.4"}
        }])
    );
}

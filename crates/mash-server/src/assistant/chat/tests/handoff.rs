use super::{Event, StatusCode, Value, ask_messages, json, sse, tool};
use mash_protocol::shared::protocol::assistant::{FINISH_HANDOFF, Gap, GapKind};

fn finish(answer: &str, gaps: &Value) -> String {
    let arguments = json!({"answer":answer,"gaps":gaps}).to_string();
    sse(
        &json!({"tool_calls":[tool(0,"finish",FINISH_HANDOFF,&arguments)]}),
        "tool_calls",
    )
}

#[tokio::test]
async fn mashy_handoff_returns_cited_facts_and_a_gap_the_caller_can_resolve() {
    let (events, requests, _) = ask_messages(
        json!([{"role":"user","content":"Did the port 8080 decision ship?"}]),
        true,
        true,
        |turn, body| {
            let tools = body["tools"].as_array().unwrap();
            assert!(tools.iter().any(|tool| tool["function"]["name"] == FINISH_HANDOFF));
            assert!(tools.iter().all(|tool| tool["function"]["name"] != "web"));
            let reply = match turn {
                0 => sse(
                    &json!({"tool_calls":[tool(0,"decision","read_chat",r#"{"chat_id":"fixture-chat"}"#)]}),
                    "tool_calls",
                ),
                1 => {
                    assert!(body.to_string().contains("The fixture uses port 8080."));
                    finish(
                    "The [port decision](chat:fixture-chat?message=fixture-message) was to use 8080. [Invented](chat:unseen) is unverified.",
                    &json!([{
                        "kind":"external_verification",
                        "question":"Which release contains the port change?",
                        "why":"The decision does not establish shipment.",
                        "reference":"example/atlas#42"
                    }]),
                    )
                }
                _ => panic!("a handoff must finish without another model request"),
            };
            (StatusCode::OK, reply)
        },
    ).await;
    assert_eq!(requests.len(), 2);
    assert!(
        matches!(&events[1], Event::Text { delta } if delta.contains("chat:fixture-chat?message=fixture-message") && !delta.contains("chat:unseen"))
    );
    assert_eq!(
        events[2],
        Event::Handoff {
            gaps: vec![Gap {
                kind: GapKind::ExternalVerification,
                question: "Which release contains the port change?".into(),
                why: "The decision does not establish shipment.".into(),
                reference: Some("example/atlas#42".into()),
            }],
        }
    );
    assert_eq!(events.last(), Some(&Event::Done { partial: false }));
}

#[tokio::test]
async fn mashy_handoff_accepts_the_callers_finding_in_a_normal_follow_up() {
    let (events, requests, _) = ask_messages(
        json!([
            {"role":"user","content":"Did the port decision ship?"},
            {"role":"assistant","content":"The port was agreed. Shipment needs checking."},
            {"role":"user","content":"I checked the release manifest. It lists the port change in v2.4. What can we establish?"}
        ]),
        true,
        false,
        |turn, body| {
            assert_eq!(turn, 0);
            assert!(body.to_string().contains("Attribute it to the caller"));
            let last = body["messages"].as_array().unwrap().last().unwrap();
            assert_eq!(last["role"], "user");
            assert!(last["content"].to_string().contains("v2.4"));
            (StatusCode::OK, finish("The caller reports that v2.4 contains the port change.", &json!([])))
        },
    ).await;
    assert_eq!(requests.len(), 1);
    assert_eq!(events[1], Event::Handoff { gaps: vec![] });
    assert_eq!(events.last(), Some(&Event::Done { partial: false }));
}

#[tokio::test]
async fn mashy_handoff_without_a_structured_reply_preserves_the_partial_answer() {
    let (events, _, _) = ask_messages(
        json!([{"role":"user","content":"Did it ship?"}]),
        true,
        false,
        |_, _| {
            (
                StatusCode::OK,
                sse(
                    &json!({"content":"I could not establish shipment."}),
                    "stop",
                ),
            )
        },
    )
    .await;
    assert_eq!(
        events,
        vec![
            Event::Text {
                delta: "I could not establish shipment.".into()
            },
            Event::Done { partial: true },
        ]
    );
}

use super::{Event, StatusCode, ask_timed, json, sse, tool};

mod volume;

#[tokio::test]
async fn project_reports_reach_the_model_with_scoped_evidence_and_citations() {
    let (events, requests, timing) = ask_timed("Catch me up on Atlas, then explain the decision and the failed tool.", true, |turn, body| {
        let response = match turn {
            0 => sse(&json!({"tool_calls":[
                tool(0,"brief","project_brief",r#"{"project":"Atlas","period":{"from":"1970-01-01","to":"1970-01-01"}}"#),
                tool(1,"trace","decision_follow_through",r#"{"project":"github.com/example/atlas","subject":"port 8080","period":{"from":"1970-01-01","to":"1970-01-01"}}"#),
                tool(2,"failures","recurring_failures",r#"{"project":"github.com/example/atlas","tool":"fixture_tool","period":{"from":"1970-01-01","to":"1970-01-01"}}"#),
                tool(3,"compare","compare_periods",r#"{"project":"Atlas","baseline":{"from":"1970-01-01","to":"1970-01-01"},"current":{"from":"1970-01-02","to":"1970-01-02"}}"#),
                tool(4,"wrong-project","project_brief",r#"{"project":"Wrong Project","period":{"from":"1970-01-01","to":"1970-01-01"}}"#),
            ]}), "tool_calls"),
            1 => {
                let result = |id| body["messages"].as_array().unwrap().iter()
                    .find(|message| message["role"]=="tool" && message["tool_call_id"]==id)
                    .unwrap().to_string().replace("\\\"", "\"");
                for (id, expected) in [
                    ("brief", ["recent_chat", "saved_decision", "tool_failure"]),
                    ("trace", ["It matches the fixture router.", "github.com/example/atlas#42", "mentioned"]),
                    ("failures", ["fixture_tool", "fixture-result", "\"failures\":1"]),
                    ("compare", ["\"period\":\"baseline\"", "\"period\":\"current\"", "\"recorded_failures\":1"]),
                    ("wrong-project", ["\"chats\":0", "\"annotated_chats\":0", "coverage"]),
                ] {
                    let shown = result(id);
                    for wanted in expected { assert!(shown.contains(wanted), "{id}: missing {wanted}: {shown}"); }
                    assert!(!shown.contains("private-fixture-tool-output-canary"));
                }
                assert!(result("compare").contains("\"messages\":4"));
                assert!(!result("wrong-project").contains("fixture-chat"));
                sse(&json!({"content":"See the [decision](chat:fixture-chat?message=fixture-message), [failure](chat:fixture-chat?message=fixture-result), and [PR mention](chat:fixture-chat?message=fixture-followup)."}), "stop")
            }
            _ => panic!("unexpected third model request"),
        };
        (StatusCode::OK, response)
    }).await;
    assert_eq!(requests.len(), 2);
    assert_eq!(events.last(), Some(&Event::Done { partial: false }));
    let text: String = events
        .into_iter()
        .filter_map(|event| match event {
            Event::Text { delta } => Some(delta),
            _ => None,
        })
        .collect();
    for id in ["fixture-message", "fixture-result", "fixture-followup"] {
        assert!(
            text.contains(&format!("chat:fixture-chat?message={id}")),
            "{text}"
        );
    }
    println!(
        "project_tool_replay model_turns={} first_answer_ms={:?} total_ms={}",
        requests.len(),
        timing.first_answer_ms,
        timing.total_ms
    );
}

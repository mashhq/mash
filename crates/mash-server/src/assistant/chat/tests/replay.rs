//! A scripted replay of questions people ask Mashy. The model endpoint is
//! local and deterministic, and the tools read a disposable canonical store.
use super::{Event, StatusCode, Value, ask_timed, json, sse, tool};

struct Case {
    question: &'static str,
    lookup: &'static str,
    arguments: &'static str,
    evidence: &'static [&'static str],
    answer: &'static str,
    source: Option<&'static str>,
}

const CASES: &[Case] = &[
    Case {
        question: "Why did we choose port 8080?",
        lookup: "decision_history",
        arguments: r#"{"scope":{"chat_id":"fixture-chat"},"subject":"port 8080"}"#,
        evidence: &[
            "saved decision",
            "It matches the fixture router.",
            "message_id=fixture-message",
        ],
        answer: "Port 8080 matches the [fixture router](chat:fixture-chat?message=fixture-message).",
        source: Some("chat:fixture-chat?message=fixture-message"),
    },
    Case {
        question: "What failed when we tried it?",
        lookup: "explain_failure",
        arguments: r#"{"chat_id":"fixture-chat","tool":"fixture_tool"}"#,
        evidence: &[
            "tool_failure",
            "status: failed",
            "message_id=fixture-result",
        ],
        answer: "The [fixture tool failed](chat:fixture-chat?message=fixture-result).",
        source: Some("chat:fixture-chat?message=fixture-result"),
    },
    Case {
        question: "What changed after the decision?",
        lookup: "trace_change",
        arguments: r#"{"message_id":"fixture-message"}"#,
        evidence: &[
            "relation: mentioned",
            "github.com/example/atlas#42",
            "message_id=fixture-followup",
        ],
        answer: "The agent [mentioned PR 42](chat:fixture-chat?message=fixture-followup).",
        source: Some("chat:fixture-chat?message=fixture-followup"),
    },
    Case {
        question: "What did I work on in Atlas that day?",
        lookup: "activity",
        arguments: r#"{"from":"1970-01-01","project":"Atlas"}"#,
        evidence: &[
            "1 chats on this machine in project",
            "then 4 messages",
            "chat_id=fixture-chat",
        ],
        answer: "Atlas work was in the [router chat](chat:fixture-chat).",
        source: Some("chat:fixture-chat"),
    },
    Case {
        question: "What did I work on in a different repository that day?",
        lookup: "activity",
        arguments: r#"{"from":"1970-01-01","project":"github.com/example/other"}"#,
        evidence: &["No chat on this machine in project"],
        answer: "I found no activity in that project that day.",
        source: None,
    },
];

#[tokio::test]
async fn mashy_history_replay_checks_coverage_citations_and_timing() {
    for case in CASES {
        let (events, requests, timing) = ask_timed(case.question, true, |turn, body| {
            let reply = match turn {
                0 => {
                    assert!(body.to_string().contains(case.question));
                    sse(&json!({"tool_calls":[tool(0,"chat","read_chat",r#"{"chat_id":"fixture-chat"}"#)]}), "tool_calls")
                }
                1 => sse(&json!({"tool_calls":[tool(0,"observe",case.lookup,case.arguments)]}), "tool_calls"),
                2 => {
                    let evidence = body["messages"].as_array().unwrap().iter().find(|message| {
                        message["role"] == "tool" && message["tool_call_id"] == "observe"
                    }).map_or_else(String::new, Value::to_string);
                    for expected in case.evidence {
                        assert!(evidence.contains(expected), "{}: {evidence}", case.question);
                    }
                    assert!(!evidence.contains("private-fixture-tool-output-canary"));
                    sse(&json!({"content":case.answer}), "stop")
                }
                _ => panic!("unexpected provider turn for {}", case.question),
            };
            (StatusCode::OK, reply)
        }).await;
        assert_eq!(requests.len(), 3, "{}", case.question);
        assert_eq!(
            events.last(),
            Some(&Event::Done { partial: false }),
            "{}",
            case.question
        );
        let answer: String = events
            .iter()
            .filter_map(|event| match event {
                Event::Text { delta } => Some(delta.as_str()),
                _ => None,
            })
            .collect();
        if let Some(source) = case.source {
            assert!(answer.contains(source), "{}: {answer}", case.question);
        } else {
            assert!(!answer.contains("](chat:"), "{}: {answer}", case.question);
        }
        let first = timing
            .first_answer_ms
            .expect("first meaningful answer text");
        println!(
            "{}",
            json!({
                "question":case.question, "lookup":case.lookup, "expected_evidence":case.evidence.len(),
                "has_citation":case.source.is_some(), "model_turns":requests.len(),
                "first_answer_ms":first, "total_ms":timing.total_ms,
            })
        );
    }
}

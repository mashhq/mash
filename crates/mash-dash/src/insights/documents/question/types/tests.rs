use super::*;

fn observation(handle: &str, message: &str) -> Observation {
    let item = serde_json::from_value(serde_json::json!({
        "handle":"e1", "kind":"note", "text":"Synthetic evidence",
        "source_id":"source-a", "chat_id":"chat-a", "message_id":message,
        "node":"desktop"
    }))
    .unwrap();
    Observation {
        handle: handle.into(),
        result: Finding::Evidence(evidence::Evidence {
            items: vec![item],
            ..evidence::Evidence::default()
        }),
    }
}

fn draft(state: State, citations: &[&str]) -> Draft {
    Draft {
        state,
        parts: vec![DraftPart {
            text: "A supported claim.".into(),
            citations: citations.iter().map(|value| (*value).into()).collect(),
        }],
        limitations: vec![],
    }
}

#[test]
fn citations_resolve_only_inside_the_named_returned_observation() {
    let observations = [observation("r1", "first"), observation("r2", "second")];
    let parts = draft(State::Answered, &["r2/e1", "r1/e1"])
        .check(&observations, crate::redaction::Policy::ON)
        .unwrap();
    assert_eq!(parts[0].citations[0].message_id.as_deref(), Some("second"));
    assert_eq!(parts[0].citations[1].message_id.as_deref(), Some("first"));
    for handle in ["e1", "r3/e1", "r1/e2", "r1", "r1/e1/extra"] {
        assert!(
            draft(State::Answered, &[handle])
                .check(&observations, crate::redaction::Policy::ON)
                .is_err()
        );
    }
}

#[test]
fn unsupported_answers_and_oversized_parts_are_rejected() {
    let observations = [observation("r1", "first")];
    let check = |draft: &Draft| draft.check(&observations, crate::redaction::Policy::ON);
    assert!(check(&draft(State::Answered, &[])).is_err());
    assert!(check(&draft(State::Unanswerable, &[])).is_ok());
    assert!(check(&draft(State::Clarify, &["invented"])).is_err());
    let mut answer = draft(State::Answered, &["r1/e1"]);
    answer.parts[0].text = "x".repeat(8_001);
    assert!(check(&answer).is_err());
    answer.parts[0].text = "A bounded claim".into();
    answer.parts[0].citations = vec!["r1/e1".into(); 21];
    assert!(check(&answer).is_err());
    answer.parts[0].citations = vec!["r1/e1".into()];
    answer.limitations = vec!["x".repeat(2_001)];
    assert!(check(&answer).is_err());
}

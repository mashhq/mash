//! Wire compatibility at the portable reflection boundary.
use super::*;
use mash_model::topic_icon::TopicIcon;
use serde_json::{Value, json};

fn writeup() -> Value {
    json!({
        "kind": "reflection", "format_version": 1,
        "period": {"start": "2026-11-01T00:00:00Z", "end": "2026-12-01T00:00:00Z",
                   "time_zone": "UTC"},
        "source_revision": "fixture", "generated_by": {"via": "mashy"},
        "generated_at": "2026-12-01T00:00:00Z", "headline": "A month", "summary": "Work",
        "topics": [{"name": "Rust", "description": "Types", "chats": []}],
        "areas": [{"area": "code_quality", "chats": []}],
        "observations": [], "projects": [], "frictions": [], "automations": [],
        "questions": [{"text": "What next?", "prompt": "Review the month"}]
    })
}

#[test]
fn reflection_writeup_wire_defaults_and_strict_fields_survive_the_move() {
    let value = writeup();
    let writeup: Writeup = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(writeup.generated_by.agent, None);
    assert_eq!(writeup.generated_by.model, None);
    assert_eq!(writeup.time_pattern, None);
    assert_eq!(writeup.topics[0].icon, None);
    assert_eq!(writeup.topics[0].share, None);
    assert!(writeup.areas[0].projects.is_empty());
    assert_eq!(writeup.areas[0].share, None);
    let wire = serde_json::to_value(&writeup).unwrap();
    assert!(wire["topics"][0].get("icon").is_none());
    assert!(wire.get("time_pattern_icon").is_none());
    assert_eq!(wire["generated_by"]["model"], Value::Null);
    let mut unknown = value;
    unknown["topics"][0]["guess"] = json!(true);
    assert!(serde_json::from_value::<Writeup>(unknown).is_err());
    assert_eq!(Area::ALL.len(), 11);
    assert_eq!(Area::ALL[0], Area::UiUx);
    assert_eq!(Area::ALL[10], Area::Communication);
}

#[test]
fn reflection_prompt_wire_keeps_defaults_and_rejects_scoped_application_requests() {
    let reference = json!({"source_id": "s", "chat_id": "c", "message_id": "m"});
    let score: PromptScore =
        serde_json::from_value(json!({"ref": reference, "score": 0.8})).unwrap();
    assert_eq!(score.input, None);
    assert_eq!(
        serde_json::to_value(score).unwrap(),
        json!({"ref": reference, "score": 0.8})
    );
    let wire = json!({"kind": "reflection_prompts_result", "prompts": 1,
        "candidates": [{"ref": reference, "agent_said": "Done", "person_wrote": "Check"}]});
    let candidates: Candidates = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!((candidates.reused, candidates.dropped), (0, 0));
    assert_eq!(candidates.candidates[0].input, None);
    let mut scoped = wire;
    scoped["scope"] = json!({});
    assert!(serde_json::from_value::<Candidates>(scoped).is_err());
}

#[test]
fn reflection_icons_validate_fields_and_expose_borrowed_fallback_slots() {
    let mut value = writeup();
    value["topics"][0]["icon"] = json!("not-a-topic-icon");
    value["time_pattern"] = json!("Late evenings");
    value["time_pattern_icon"] = json!("not-a-topic-icon");
    let observation = json!({"title": "Review", "detail": "Check changes", "evidence": []});
    value["observations"] = json!([observation]);
    value["projects"] = json!([{"repository": "atlas", "tendencies": [observation]}]);
    value["frictions"] = json!([{"title": "Retry", "detail": "Read failures", "evidence": [],
        "fix": {"title": "Check", "detail": "Review first"}}]);
    value["automations"] = json!([{"based_on": {"kind": "instruction", "n": 1},
        "instruction": "Run checks", "times": 2, "chats": 2, "evidence": [],
        "automation": {"kind": "skill", "title": "Check", "detail": "Review", "draft": "Run tests"}}]);
    let mut writeup: Writeup = serde_json::from_value(value).unwrap();
    let problems = writeup.icon_problems();
    assert_eq!(problems.len(), 2);
    assert!(problems[0].starts_with("topics[0].icon: is not a topic icon;"));
    assert!(problems[1].starts_with("time_pattern_icon: is not a topic icon;"));
    let replacement: TopicIcon = serde_json::from_value(json!("code")).unwrap();
    assert!(replacement.known());
    let slots = writeup.icon_slots();
    assert_eq!(slots.len(), 8);
    for slot in slots {
        assert_ne!(slot.words, "");
        *slot.icon = Some(replacement);
    }
    assert_eq!(writeup.icon_problems(), Vec::<String>::new());
    assert_eq!(writeup.questions[0].icon, Some(replacement));
    assert_eq!(writeup.frictions[0].fix.icon, Some(replacement));
    assert!(writeup.frictions[0].fix.actions.is_empty());
    assert_eq!(writeup.time_pattern_icon, Some(replacement));
}

#[test]
fn reflection_memory_preserves_optional_reads_and_every_cited_icon_slot() {
    let rows = MemoryRows {
        records: Vec::new(),
        links: Vec::new(),
        reads: None,
    };
    assert_eq!(
        serde_json::to_value(&rows).unwrap(),
        json!({"records": [], "links": []})
    );
    let with_reads = MemoryRows {
        reads: Some(Vec::new()),
        ..rows
    };
    assert_eq!(
        serde_json::to_value(with_reads).unwrap()["reads"],
        json!([])
    );
    let cited = json!({"source_id": "s", "node": "laptop", "record_id": "r",
        "kind": "decision", "statement": "Review before deploying", "truncated": false,
        "project": null, "agent": null, "saved_at": "2026-11-01T00:00:00Z", "evidence": null});
    let mut facts: MemoryFacts = serde_json::from_value(json!({
        "kind": "reflection_memory", "saved": 1, "standing": 1,
        "settled": [{"name": null, "records": 1, "example": cited}],
        "changed_mind": [{"was": cited, "now": cited, "changed_at": "now"}],
        "changes": 1, "ended": [{"record": cited, "ended_at": "now"}], "endings": 1
    }))
    .unwrap();
    assert!(facts.leaned_on.is_none());
    assert!(
        serde_json::to_value(&facts).unwrap()["settled"][0]["example"]
            .get("icon")
            .is_none()
    );
    facts.leaned_on = Some(vec![LeanedOn {
        record: serde_json::from_value(cited).unwrap(),
        asked: 2,
        agents: vec!["codex".into()],
    }]);
    let slots = facts.icon_slots();
    assert_eq!(slots.len(), 5);
    for slot in slots {
        assert_eq!(slot.words, "Review before deploying");
        *slot.icon = Some(TopicIcon::Code);
    }
    assert_eq!(
        facts.leaned_on.unwrap()[0].record.icon,
        Some(TopicIcon::Code)
    );
}

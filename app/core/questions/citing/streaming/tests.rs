use super::*;
use crate::core::questions::answer::Part;

fn evidence() -> StepResult {
    super::super::tests::evidence()
}

fn part(text: &str, handle: &str) -> String {
    serde_json::json!({"text": text, "cites": [handle], "figures": []}).to_string()
}

#[test]
fn complete_cited_part_arrives_before_the_rest_of_the_reply() {
    let steps = [evidence()];
    let (progress, receiver) = Progress::channel();
    let mut reading = Reading::new("What happened?", &steps, &progress);
    let first = part("The build passed.", "e1");
    reading.observe(Some("{\"parts\":["));
    reading.observe(Some(&first[..first.len() - 1]));
    assert_eq!(receiver.borrow().parts, Vec::<Part>::new());
    reading.observe(Some("}"));
    let snapshot = receiver.borrow().clone();
    assert_eq!(snapshot.parts.len(), 1);
    assert_eq!(
        snapshot.parts[0].citations[0].message_id.as_deref(),
        Some("message")
    );
    reading.observe(Some("] , \"unrecorded\": []}"));
    assert_eq!(receiver.borrow().parts.len(), 1);
}

#[test]
fn json_strings_escapes_field_order_and_every_character_boundary_are_supported() {
    let steps = [evidence()];
    let text = "The build passed: ‘yes’ { [ \"quoted\" ] } \\ ready.";
    let reply = format!("{{\"unrecorded\":[],\"parts\":[{}]}}", part(text, "[E1]"));
    let (progress, receiver) = Progress::channel();
    let mut reading = Reading::new("What happened?", &steps, &progress);
    for character in reply.chars() {
        reading.observe(Some(&character.to_string()));
    }
    assert_eq!(receiver.borrow().parts[0].text, text);
    assert!(!reading.failed);
}

#[test]
fn unknown_handles_and_unsupported_numbers_never_reach_progress() {
    let steps = [evidence()];
    for invalid in [
        part("The build passed.", "e99"),
        part("99 builds passed.", "e1"),
    ] {
        let (progress, receiver) = Progress::channel();
        let mut reading = Reading::new("What happened?", &steps, &progress);
        reading.observe(Some(&format!("{{\"parts\":[{invalid}")));
        assert_eq!(receiver.borrow().parts, Vec::<Part>::new());
        assert!(reading.failed);
    }
}

#[test]
fn correction_replaces_the_draft_and_failure_clears_all_parts() {
    let steps = [evidence()];
    let (progress, receiver) = Progress::channel();
    let mut reading = Reading::new("What happened?", &steps, &progress);
    let prefix = format!("{{\"parts\":[{}", part("The build passed.", "e1"));
    reading.observe(Some(&prefix));
    assert_eq!(receiver.borrow().parts.len(), 1);
    reading.observe(Some(&format!(",{}", part("99 builds passed.", "e1"))));
    assert_eq!(receiver.borrow().parts, Vec::<Part>::new());
    reading.observe(None);
    reading.observe(Some(&prefix));
    assert_eq!(receiver.borrow().parts.len(), 1);
    reading.observe(None);
    assert_eq!(receiver.borrow().parts, Vec::<Part>::new());
}

#[test]
fn malformed_schema_trailing_text_and_oversize_responses_clear_the_draft() {
    let steps = [evidence()];
    let prefix = format!("{{\"parts\":[{}", part("The build passed.", "e1"));
    for tail in [
        "],\"parts\":[]}",
        "],\"unknown\":[]}",
        "]}",
        "],\"unrecorded\":[]}extra",
        ", {\"text\":\"uncited\", \"cites\":[], \"figures\":[]}]",
    ] {
        let (progress, receiver) = Progress::channel();
        let mut reading = Reading::new("What happened?", &steps, &progress);
        reading.observe(Some(&prefix));
        reading.observe(Some(tail));
        assert!(receiver.borrow().parts.is_empty(), "{tail}");
        assert!(reading.failed);
    }
    let (progress, receiver) = Progress::channel();
    let mut reading = Reading::new("What happened?", &steps, &progress);
    reading.observe(Some(&prefix));
    reading.observe(Some(&" ".repeat(MAX_BYTES)));
    assert_eq!(receiver.borrow().parts, Vec::<Part>::new());
    assert_eq!(reading.text, "");
}

#[test]
fn slow_reader_sees_the_latest_replacement_including_a_reset() {
    let steps = [evidence()];
    let (progress, mut receiver) = Progress::channel();
    let mut reading = Reading::new("What happened?", &steps, &progress);
    reading.observe(Some(&format!(
        "{{\"parts\":[{}",
        part("The build passed.", "e1")
    )));
    reading.observe(None);
    assert!(receiver.has_changed().unwrap());
    assert_eq!(receiver.borrow_and_update().parts, Vec::<Part>::new());
    progress.finish(false);
    assert_eq!(
        receiver.borrow().phase,
        crate::core::questions::progress::Phase::Failed
    );
}

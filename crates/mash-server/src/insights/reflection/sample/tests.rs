use super::*;
use crate::insights::reflection::{facts, history, period};
use mash_protocol::{analytics::Dataset, insights::reflection::Period};
use serde::Deserialize;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Goldens {
    period: Period,
    cases: Vec<Case>,
    substantive: Vec<(String, bool)>,
    spread: Vec<Vec<usize>>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    dataset: Dataset,
    sample: Vec<SampleMessage>,
}
fn cases() -> Goldens {
    serde_json::from_str(include_str!("goldens.json")).unwrap()
}
fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: 64 * 1024 * 1024,
    }
}

#[test]
fn insights_reflection_sample_matches_actual_original_rotation_replies_and_bounds() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let cases = cases();
    assert_eq!(cases.cases.len(), 5);
    let period = period::resolve(&cases.period, &work).unwrap();
    for case in cases.cases {
        let history = history::read(&case.dataset, &period, true, &work).unwrap();
        let core = facts::prepare(&history, &work).unwrap();
        let result = build(&history, &core, &work).unwrap();
        assert_eq!(
            serde_json::to_value(&result).unwrap(),
            serde_json::to_value(&case.sample).unwrap(),
            "{}",
            case.name
        );
        assert!(result.len() <= MAX_MESSAGES);
        assert!(
            result
                .iter()
                .map(|message| message.text.chars().count())
                .sum::<usize>()
                <= MAX_TOTAL_CHARACTERS
        );
        for message in &result {
            let key = (
                &*message.reference.source_id,
                &*message.reference.chat_id,
                &*message.reference.message_id,
            );
            assert!(history.messages[&key].content.starts_with(&message.text));
        }
        match case.name.as_str() {
            "message-cap" => assert_eq!(result.len(), MAX_MESSAGES),
            "unicode-total-character-cap" => assert_eq!(result.len(), 50),
            "empty" => assert!(result.is_empty()),
            _ => {}
        }
    }
    for (text, expected) in cases.substantive {
        assert_eq!(substantive(&text, &work).unwrap(), expected, "{text}");
    }
    for (count, expected) in cases.spread.into_iter().enumerate() {
        assert_eq!(
            order::spread(count, &work).unwrap(),
            expected,
            "spread{count}"
        );
    }
}

#[test]
fn insights_reflection_sample_reserves_history_and_core_and_obeys_interruption() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let cases = cases();
    let period = period::resolve(&cases.period, &work).unwrap();
    let case = &cases.cases[0];
    let history = history::read(&case.dataset, &period, true, &work).unwrap();
    let core = facts::prepare(&history, &work).unwrap();
    let limited = Work {
        max_bytes: history.retained_bytes(&work).unwrap() + core.retained_bytes,
        ..work
    };
    assert!(matches!(
        build(&history, &core, &limited),
        Err(super::super::Error::Work(Error::Budget))
    ));
    signal.store(true, Ordering::Relaxed);
    assert!(build(&history, &core, &work).is_err());
}

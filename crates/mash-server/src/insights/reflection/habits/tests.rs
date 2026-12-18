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
    lines: Vec<(String, Vec<(String, String)>)>,
    words: Vec<(String, Vec<String>)>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    dataset: Dataset,
    repeated: Vec<RepeatedInstruction>,
    similar: Vec<SimilarInstruction>,
}
fn goldens() -> Goldens {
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
fn insights_reflection_instruction_habits_match_original_fresh_lineages_and_wordings() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let goldens = goldens();
    let period = period::resolve(&goldens.period, &work).unwrap();
    assert_eq!(goldens.cases.len(), 7);
    for case in goldens.cases {
        let history = history::read(&case.dataset, &period, true, &work).unwrap();
        let core = facts::prepare(&history, &work).unwrap();
        let (repeated, similar) = build(&history, &core, &work).unwrap();
        assert_eq!(
            serde_json::to_value(&repeated).unwrap(),
            serde_json::to_value(&case.repeated).unwrap(),
            "{} exact",
            case.name
        );
        assert_eq!(
            serde_json::to_value(&similar).unwrap(),
            serde_json::to_value(&case.similar).unwrap(),
            "{} near",
            case.name
        );
        assert!(repeated.len() <= 10 && similar.len() <= 10);
        assert!(repeated.iter().all(|item| item.messages.len() <= 8));
        if case.name == "top-ten-and-eight-reference-caps" {
            assert_eq!(repeated.len(), 10);
            assert_eq!(repeated[0].messages.len(), 8);
        }
    }
    for (text, expected) in goldens.lines {
        let mut found = Vec::new();
        let mut seen = BTreeSet::new();
        lines::visit(&text, &work, |line| {
            let key = lines::normalized(line, &work)?;
            if seen.insert(key.clone()) {
                found.push((key, line.to_owned()));
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(found, expected, "candidate lines {text}");
    }
    for (text, expected) in goldens.words {
        assert_eq!(
            similar::words(&text, &work)
                .unwrap()
                .into_iter()
                .collect::<Vec<_>>(),
            expected,
            "word filtering {text}"
        );
    }
}

#[test]
fn insights_reflection_instruction_habits_reserve_live_inputs_and_obey_interruption() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let goldens = goldens();
    let period = period::resolve(&goldens.period, &work).unwrap();
    let history = history::read(&goldens.cases[0].dataset, &period, true, &work).unwrap();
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

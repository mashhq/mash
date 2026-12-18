use super::*;
use mash_protocol::{analytics::Dataset, insights::reflection::Period};
use serde::Deserialize;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Corpus {
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    dataset: Dataset,
    period: Period,
    facts: Context,
    provenance: Provenance,
    writeup: Writeup,
    drafts: Vec<Outcome>,
}
#[derive(Deserialize)]
struct Outcome {
    input: Draft,
    output: Option<Draft>,
    error: Option<Failure>,
}
#[derive(Deserialize)]
struct Failure {
    code: String,
    message: String,
}
fn corpus() -> Corpus {
    serde_json::from_str(include_str!("goldens.json")).unwrap()
}
fn work(cancelled: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(60),
        cancelled,
        max_bytes: 64 * 1024 * 1024,
    }
}

#[test]
fn genuine_python_independent_section_checks_and_counts() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let corpus = corpus();
    assert_eq!(corpus.cases.len() * 9, 612);
    for case in corpus.cases {
        let period = super::super::period::resolve(&case.period, &work).unwrap();
        let history = super::super::history::read(&case.dataset, &period, true, &work).unwrap();
        let original_facts = serde_json::to_value(&case.facts).unwrap();
        for (split, outcome) in split(case.writeup).into_iter().zip(case.drafts) {
            let kind = outcome.input.kind();
            assert_eq!(
                serde_json::to_value(split).unwrap(),
                serde_json::to_value(&outcome.input).unwrap(),
                "{}: splitting {kind:?} must retain every original field",
                case.name
            );
            let result = checked(
                outcome.input,
                case.provenance.clone(),
                &history,
                &case.facts,
                &work,
            );
            match (result, outcome.output, outcome.error) {
                (Ok(actual), Some(expected), None) => assert_eq!(
                    serde_json::to_value(actual).unwrap(),
                    serde_json::to_value(expected).unwrap(),
                    "{}: measured {kind:?}",
                    case.name
                ),
                (Err(checks::Error::InvalidWriteup(actual)), None, Some(expected)) => {
                    assert_eq!(expected.code, "invalid_writeup");
                    assert_eq!(actual, expected.message, "{}: {kind:?}", case.name);
                }
                (actual, expected, error) => panic!(
                    "{}: {kind:?}: actual={actual:?}, expected={expected:?}, error={:?}",
                    case.name,
                    error.map(|error| error.message)
                ),
            }
        }
        assert_eq!(serde_json::to_value(case.facts).unwrap(), original_facts);
    }
}

#[test]
fn independent_section_checks_stop_for_budget_cancellation_and_deadline() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let case = corpus().cases.remove(0);
    let period = super::super::period::resolve(&case.period, &work).unwrap();
    let history = super::super::history::read(&case.dataset, &period, true, &work).unwrap();
    let draft = case.drafts[0].input.clone();
    let check = |work: &Work<'_>| {
        checked(
            draft.clone(),
            case.provenance.clone(),
            &history,
            &case.facts,
            work,
        )
    };
    assert!(matches!(
        check(&Work {
            max_bytes: 0,
            ..work
        }),
        Err(checks::Error::History(super::super::Error::Work(
            super::super::topics::Error::Budget
        )))
    ));
    cancelled.store(true, Ordering::Relaxed);
    assert!(matches!(
        check(&work),
        Err(checks::Error::History(super::super::Error::Work(
            super::super::topics::Error::Cancelled
        )))
    ));
    cancelled.store(false, Ordering::Relaxed);
    assert!(matches!(
        check(&Work {
            deadline: Instant::now(),
            ..work
        }),
        Err(checks::Error::History(super::super::Error::Work(
            super::super::topics::Error::Deadline
        )))
    ));
}

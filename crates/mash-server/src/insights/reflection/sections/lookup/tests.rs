use super::*;
use mash_protocol::{
    analytics::Dataset,
    insights::{documents::Definition, reflection::Period},
};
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
    input: Input,
    output: Option<LookupResult>,
    error: Option<Failure>,
    validated_lookup: Option<Lookup>,
}
#[derive(Deserialize)]
struct Input {
    dataset: Dataset,
    period: Period,
    definition: Definition,
    lookup: serde_json::Value,
    expected_source_revision: String,
    expected_history_fingerprint: String,
}
#[derive(Deserialize)]
struct Failure {
    code: String,
}
fn corpus() -> Vec<Case> {
    serde_json::from_str::<Corpus>(include_str!("oracles.json"))
        .unwrap()
        .cases
}
fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        max_bytes: 64 * 1024 * 1024,
        deadline: Instant::now() + Duration::from_secs(60),
        cancelled: signal,
    }
}
fn request(input: &Input) -> std::result::Result<Request, serde_json::Error> {
    Ok(Request {
        lookup: serde_json::from_value(input.lookup.clone())?,
        expected_source_revision: input.expected_source_revision.clone(),
        expected_history_fingerprint: input.expected_history_fingerprint.clone(),
    })
}
fn code(error: &Error) -> &'static str {
    match error {
        Error::InvalidRequest => "invalid_request",
        Error::EvidenceChanged => "report_evidence_changed",
        Error::History(_) => panic!("unexpected: {error:?}"),
    }
}

#[test]
fn genuine_cpython312_public_lookups_match_all_frozen_outcomes() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut cases = corpus();
    assert_eq!(cases.len(), 44);
    let boundaries = serde_json::from_str::<Corpus>(include_str!("boundaries.json"))
        .unwrap()
        .cases;
    assert_eq!(boundaries.len(), 7);
    cases.extend(boundaries);
    for case in cases {
        let period = reflection::period::resolve(&case.input.period, &work).unwrap();
        let history = reflection::history::read(
            &case.input.dataset,
            &period,
            case.input.definition.scope.exclude_subagents,
            &work,
        )
        .unwrap();
        let actual = match request(&case.input) {
            Ok(value) => execute(&history, value, &work),
            Err(_) => Err(Error::InvalidRequest),
        };
        match (actual, case.output, case.error) {
            (Ok(actual), Some(expected), None) => assert_eq!(
                serde_json::to_value(actual).unwrap(),
                serde_json::to_value(expected).unwrap(),
                "{}",
                case.name
            ),
            (Err(actual), None, Some(expected)) => {
                assert_eq!(code(&actual), expected.code, "{}", case.name);
            }
            (actual, expected, failure) => panic!(
                "{}: actual={actual:?} expected={expected:?} error={:?}",
                case.name,
                failure.map(|error| error.code)
            ),
        }
        if let Some(expected) = case.validated_lookup {
            let mut actual: Lookup = serde_json::from_value(case.input.lookup).unwrap();
            bounds::validate(&mut actual, &work).unwrap();
            assert_eq!(
                serde_json::to_value(actual).unwrap(),
                serde_json::to_value(expected).unwrap(),
                "{}: original query trim",
                case.name
            );
        }
    }
}

#[test]
fn genuine_original_duplicate_ordinal_is_refused_before_lookup_too() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut cases = serde_json::from_str::<Corpus>(include_str!("probes.json"))
        .unwrap()
        .cases;
    assert_eq!(cases.len(), 1);
    let case = cases.remove(0);
    assert_eq!(case.error.unwrap().code, "invalid_dataset");
    let period = reflection::period::resolve(&case.input.period, &work).unwrap();
    assert!(matches!(
        reflection::history::read(&case.input.dataset, &period, true, &work),
        Err(reflection::Error::InvalidDataset(
            "Duplicate message ordinal."
        ))
    ));
}

#[test]
fn lookup_counts_spare_owned_capacity_and_stops_before_output() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let case = corpus()
        .into_iter()
        .find(|case| case.name == "scoped-read")
        .unwrap();
    let period = reflection::period::resolve(&case.input.period, &work).unwrap();
    let history = reflection::history::read(&case.input.dataset, &period, true, &work).unwrap();
    let mut value = request(&case.input).unwrap();
    value.expected_source_revision.reserve(512 * 1024);
    let bytes = request_bytes(&value, &work).unwrap();
    let exact = Work {
        max_bytes: bytes,
        deadline: work.deadline,
        cancelled: &signal,
    };
    assert_eq!(request_bytes(&value, &exact).unwrap(), bytes);
    assert!(
        request_bytes(
            &value,
            &Work {
                max_bytes: bytes - 1,
                ..exact
            }
        )
        .is_err()
    );
    let too_small = Work {
        max_bytes: history.retained_bytes(&work).unwrap() + bytes - 1,
        deadline: work.deadline,
        cancelled: &signal,
    };
    assert!(matches!(
        execute(&history, value, &too_small),
        Err(Error::History(reflection::Error::Work(
            reflection::topics::Error::Budget
        )))
    ));
    let mut answer = execute(&history, request(&case.input).unwrap(), &work).unwrap();
    answer.messages.reserve(100);
    answer.messages[0].text.reserve(512 * 1024);
    let bytes = response_bytes(&answer, &work).unwrap();
    let exact = Work {
        max_bytes: bytes,
        deadline: work.deadline,
        cancelled: &signal,
    };
    assert_eq!(response_bytes(&answer, &exact).unwrap(), bytes);
    assert!(
        response_bytes(
            &answer,
            &Work {
                max_bytes: bytes - 1,
                ..exact
            }
        )
        .is_err()
    );
    signal.store(true, Ordering::Relaxed);
    assert!(execute(&history, request(&case.input).unwrap(), &work).is_err());
    signal.store(false, Ordering::Relaxed);
    let elapsed = Work {
        deadline: Instant::now(),
        ..work
    };
    assert!(execute(&history, request(&case.input).unwrap(), &elapsed).is_err());
}

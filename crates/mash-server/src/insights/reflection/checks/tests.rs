use super::*;
use mash_protocol::{analytics::Dataset, insights::reflection::Period};
use serde::Deserialize;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Corpus {
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Failure {
    code: String,
    message: String,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    dataset: Dataset,
    period: Period,
    facts: Context,
    writeup: Writeup,
    fields: Option<Vec<String>>,
    error: Option<Failure>,
    still_cited: bool,
    counted: Writeup,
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
fn field(value: &str) -> Field {
    match value {
        "summary" => Field::Summary,
        "topics" => Field::Topics,
        "areas" => Field::Areas,
        "observations" => Field::Observations,
        "projects" => Field::Projects,
        "frictions" => Field::Frictions,
        "automations" => Field::Automations,
        "questions" => Field::Questions,
        "time_pattern" => Field::TimePattern,
        _ => panic!("unknown fixture field {value}"),
    }
}

#[test]
fn genuine_python_writeup_checks_counts_and_citations() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let corpus = corpus();
    assert!(corpus.cases.len() >= 58);
    for mut case in corpus.cases {
        let period = period::resolve(&case.period, &work).unwrap();
        let history = super::super::history::read(&case.dataset, &period, true, &work).unwrap();
        let selected = case
            .fields
            .as_ref()
            .map(|values| values.iter().map(|v| field(v)).collect::<Vec<_>>());
        let original = serde_json::to_value(&case.writeup).unwrap();
        let original_facts = serde_json::to_value(&case.facts).unwrap();
        let result = validate(
            &case.writeup,
            &history,
            &case.facts,
            selected.as_deref(),
            &work,
        );
        match (result, case.error) {
            (Ok(()), None) => {}
            (Err(Error::InvalidWriteup(message)), Some(expected)) => {
                assert_eq!(expected.code, "invalid_writeup");
                assert_eq!(message, expected.message, "{}", case.name);
            }
            (actual, expected) => panic!(
                "{}: actual={actual:?}, expected error={}",
                case.name,
                expected.is_some()
            ),
        }
        assert_eq!(
            serde_json::to_value(&case.writeup).unwrap(),
            original,
            "validation must not rewrite {}",
            case.name
        );
        assert_eq!(
            still_cited(&case.writeup, &history, &work).unwrap(),
            case.still_cited,
            "{}",
            case.name
        );
        with_counts_and_shares(&mut case.writeup, &history, &case.facts, &work).unwrap();
        assert_eq!(
            serde_json::to_value(&case.facts).unwrap(),
            original_facts,
            "checks must preserve paid facts and memory: {}",
            case.name
        );
        assert_eq!(
            serde_json::to_value(&case.writeup).unwrap(),
            serde_json::to_value(&case.counted).unwrap(),
            "complete counted writeup: {}",
            case.name
        );
    }
}

#[test]
fn context_counter_charges_paid_friction_and_nested_memory_capacities() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let mut case = corpus()
        .cases
        .into_iter()
        .find(|case| case.name == "paid-facts-and-memory-remain-unchanged")
        .unwrap();
    let before = super::super::context_size::retained_bytes(&case.facts, &work).unwrap();
    let friction = case.facts.friction.as_mut().unwrap();
    assert_eq!(friction.input_tokens, 1150);
    let scorer_before = friction.scorer.capacity();
    friction.scorer.reserve_exact(1_000_000);
    let scorer_growth = friction.scorer.capacity() - scorer_before;
    let memory = case.facts.memory.as_mut().unwrap();
    let statement = &mut memory.settled[0].example.statement;
    let statement_before = statement.capacity();
    statement.reserve_exact(1_000_000);
    let statement_growth = statement.capacity() - statement_before;
    let after = super::super::context_size::retained_bytes(&case.facts, &work).unwrap();
    assert_eq!(after - before, scorer_growth + statement_growth);
    assert!(matches!(
        super::super::context_size::retained_bytes(
            &case.facts,
            &Work {
                max_bytes: after - 1,
                ..work
            }
        ),
        Err(super::super::Error::Work(
            super::super::topics::Error::Budget
        ))
    ));
}

#[test]
fn a_large_real_masked_citation_search_observes_in_flight_cancellation() {
    let cancelled = AtomicBool::new(false);
    let mut work = work(&cancelled);
    work.max_bytes = 512 * 1024 * 1024;
    let mut case = corpus().cases.remove(0);
    case.dataset.messages[0].content = "x".repeat(8 * 1024 * 1024);
    let period = period::resolve(&case.period, &work).unwrap();
    let history = super::super::history::read(&case.dataset, &period, true, &work).unwrap();
    let quote = &case.writeup.observations[0].evidence[0];
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(2));
            cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        assert!(matches!(
            text::citation_problem(quote, &history, &work),
            Err(Error::History(super::super::Error::Work(
                super::super::topics::Error::Cancelled
            )))
        ));
    });
}

#[test]
fn checks_charge_actual_context_writeup_and_error_storage() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let mut case = corpus().cases.remove(0);
    let period = period::resolve(&case.period, &work).unwrap();
    let history = super::super::history::read(&case.dataset, &period, true, &work).unwrap();
    let base = bounds::admit(&case.writeup, &history, &case.facts, &work).unwrap();
    let context_before = super::super::context_size::retained_bytes(&case.facts, &work).unwrap();
    let title_before = case.writeup.observations[0].title.capacity();
    case.facts.chats.reserve_exact(4096);
    case.writeup.observations[0].title.reserve_exact(1_000_000);
    let enlarged = bounds::admit(&case.writeup, &history, &case.facts, &work).unwrap();
    let context_growth =
        super::super::context_size::retained_bytes(&case.facts, &work).unwrap() - context_before;
    assert!(context_growth >= 4094 * size_of::<mash_protocol::insights::reflection::ContextChat>());
    assert_eq!(
        enlarged - base,
        context_growth + case.writeup.observations[0].title.capacity() - title_before
    );
    let bounded = Work {
        max_bytes: enlarged - 1,
        ..work
    };
    assert!(matches!(
        validate(&case.writeup, &history, &case.facts, None, &bounded),
        Err(Error::History(super::super::Error::Work(
            super::super::topics::Error::Budget
        )))
    ));
    let mut check = Check {
        work: &bounded,
        retained: enlarged - 1,
        problems: Vec::new(),
        problem_bytes: 0,
    };
    assert!(matches!(
        check.push("field", "problem"),
        Err(Error::History(super::super::Error::Work(
            super::super::topics::Error::Budget
        )))
    ));
}

#[test]
fn checks_stop_for_cancellation_and_deadline() {
    let cancelled = AtomicBool::new(false);
    let mut work = work(&cancelled);
    let case = corpus().cases.remove(0);
    let period = period::resolve(&case.period, &work).unwrap();
    let history = super::super::history::read(&case.dataset, &period, true, &work).unwrap();
    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(matches!(
        validate(&case.writeup, &history, &case.facts, None, &work),
        Err(Error::History(super::super::Error::Work(
            super::super::topics::Error::Cancelled
        )))
    ));
    cancelled.store(false, std::sync::atomic::Ordering::Relaxed);
    work.deadline = Instant::now();
    assert!(matches!(
        still_cited(&case.writeup, &history, &work),
        Err(Error::History(super::super::Error::Work(
            super::super::topics::Error::Deadline
        )))
    ));
}

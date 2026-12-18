use super::super::{facts, history, period, topics};
use super::*;
use mash_protocol::{
    analytics::Dataset,
    insights::reflection::{CandidatePrompt, Period, Pushback},
};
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
struct Case {
    name: String,
    dataset: Dataset,
    period: Period,
    scores: Pushback,
    candidates: Vec<CandidatePrompt>,
    standing: Vec<mash_protocol::insights::reflection::PromptScore>,
    facts: mash_protocol::insights::reflection::FrictionFacts,
    per_chat: Vec<(String, String, usize)>,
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
fn genuine_python_candidates_standing_and_paid_facts() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let corpus = corpus();
    assert!(corpus.cases.len() >= 13);
    for case in corpus.cases {
        let period = period::resolve(&case.period, &work).unwrap();
        let history = history::read(&case.dataset, &period, true, &work).unwrap();
        let core = facts::prepare(&history, &work).unwrap();
        let found = candidates(&history, &core, &work).unwrap();
        let actual: Vec<_> = found
            .items
            .iter()
            .map(|c| CandidatePrompt {
                reference: c.reference(),
                agent_said: c.agent_said.to_owned(),
                person_wrote: c.person_wrote.to_owned(),
                input: Some(c.input.clone()),
            })
            .collect();
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(case.candidates).unwrap(),
            "candidates {}",
            case.name
        );
        let original = serde_json::to_value(&case.scores).unwrap();
        assert_eq!(
            serde_json::to_value(standing(&found, &case.scores, &work).unwrap()).unwrap(),
            serde_json::to_value(case.standing).unwrap(),
            "standing {}",
            case.name
        );
        let (actual, per_chat) = pushback(&found, &case.scores, &work).unwrap();
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(case.facts).unwrap(),
            "facts {}",
            case.name
        );
        assert_eq!(
            per_chat
                .into_iter()
                .map(|((s, c), n)| (s.to_owned(), c.to_owned(), n))
                .collect::<Vec<_>>(),
            case.per_chat,
            "counts {}",
            case.name
        );
        assert_eq!(
            serde_json::to_value(&case.scores).unwrap(),
            original,
            "paid scores must never be rewritten {}",
            case.name
        );
    }
}

#[test]
fn exact_retained_inputs_and_coexisting_budget_stop_before_scoring() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let mut case = corpus().cases.remove(0);
    let period = period::resolve(&case.period, &work).unwrap();
    let history = history::read(&case.dataset, &period, true, &work).unwrap();
    let core = facts::prepare(&history, &work).unwrap();
    let mut found = candidates(&history, &core, &work).unwrap();
    let before = found.retained_bytes(&work).unwrap();
    let capacity = found.items[0].input.capacity();
    found.items[0].input.reserve_exact(1_000_000);
    assert_eq!(
        found.retained_bytes(&work).unwrap() - before,
        found.items[0].input.capacity() - capacity
    );
    let before = input_bytes(&case.scores, &work).unwrap();
    let capacity = case.scores.model.capacity();
    case.scores.model.reserve_exact(1_000_000);
    assert_eq!(
        input_bytes(&case.scores, &work).unwrap() - before,
        case.scores.model.capacity() - capacity
    );
    let before = input_bytes(&case.scores, &work).unwrap();
    let capacity = case.scores.scores.capacity();
    case.scores.scores.reserve_exact(1000);
    assert_eq!(
        input_bytes(&case.scores, &work).unwrap() - before,
        (case.scores.scores.capacity() - capacity)
            * size_of::<mash_protocol::insights::reflection::PromptScore>()
    );
    let before = input_bytes(&case.scores, &work).unwrap();
    let input = case.scores.scores[0].input.as_mut().unwrap();
    let capacity = input.capacity();
    input.reserve_exact(1_000_000);
    let growth = input.capacity() - capacity;
    assert_eq!(input_bytes(&case.scores, &work).unwrap() - before, growth);
    let max_bytes = found.ancestors(&work).unwrap()
        + found.retained_bytes(&work).unwrap()
        + input_bytes(&case.scores, &work).unwrap()
        - 1;
    assert!(matches!(
        standing(&found, &case.scores, &Work { max_bytes, ..work }),
        Err(super::super::Error::Work(topics::Error::Budget))
    ));
    let expired = Work {
        deadline: Instant::now().checked_sub(Duration::from_secs(1)).unwrap(),
        ..work
    };
    assert!(matches!(
        candidates(&history, &core, &expired),
        Err(super::super::Error::Work(topics::Error::Deadline))
    ));
    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(matches!(
        pushback(&found, &case.scores, &work),
        Err(super::super::Error::Work(topics::Error::Cancelled))
    ));
}

#[test]
fn reject_untrusted_nonprobabilities_and_wire_limits() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let mut case = corpus().cases.remove(0);
    let period = period::resolve(&case.period, &work).unwrap();
    let history = history::read(&case.dataset, &period, true, &work).unwrap();
    let core = facts::prepare(&history, &work).unwrap();
    let found = candidates(&history, &core, &work).unwrap();
    for value in [f64::NAN, f64::INFINITY, -0.1, 1.1] {
        case.scores.threshold = value;
        assert!(matches!(
            pushback(&found, &case.scores, &work),
            Err(super::super::Error::InvalidDataset(_))
        ));
        case.scores.threshold = 0.5;
        case.scores.scores[0].score = value;
        assert!(matches!(
            standing(&found, &case.scores, &work),
            Err(super::super::Error::InvalidDataset(_))
        ));
        case.scores.scores[0].score = 0.9;
    }
    case.scores.scorer.clear();
    assert!(matches!(
        standing(&found, &case.scores, &work),
        Err(super::super::Error::InvalidDataset(_))
    ));
}

use super::*;
use crate::insights::reflection::{history, period};
use mash_protocol::{
    analytics::Dataset,
    insights::reflection::{Context, InterruptedChat, MemoryRows, Period, Pushback},
};
use serde::Deserialize;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Goldens {
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    dataset: Dataset,
    period: Period,
    interruptions: Option<Vec<InterruptedChat>>,
    scores: Option<Pushback>,
    memory: Option<crate::insights::reflection::memory::tests::input::Rows>,
    context: Context,
}
fn goldens() -> Goldens {
    serde_json::from_str(include_str!("assembly_goldens.json")).unwrap()
}
fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: 64 * 1024 * 1024,
    }
}

#[test]
fn insights_reflection_complete_context_matches_original_including_paid_memory_and_projects() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let cases = goldens();
    assert_eq!(cases.cases.len(), 8);
    for case in cases.cases {
        let memory: Option<MemoryRows> = case.memory.map(Into::into);
        let period = period::resolve(&case.period, &work).unwrap();
        let history = history::read(&case.dataset, &period, true, &work).unwrap();
        let input = Inputs {
            interruptions: case.interruptions.as_ref(),
            scores: case.scores.as_ref(),
            memory: memory.as_ref(),
        };
        let before = serde_json::to_value((&case.interruptions, &case.scores, &memory)).unwrap();
        let result = build(&history, &input, &work).unwrap();
        assert_eq!(
            serde_json::to_value(&result).unwrap(),
            serde_json::to_value(case.context).unwrap(),
            "{}",
            case.name
        );
        assert_eq!(
            serde_json::to_value((&case.interruptions, &case.scores, &memory)).unwrap(),
            before,
            "{} inputs unchanged",
            case.name
        );
        if case.name == "project-person-thresholds-ranking-and-headless" {
            assert_eq!(
                result
                    .projects
                    .iter()
                    .map(|project| project.name.as_str())
                    .collect::<Vec<_>>(),
                ["delta", "alpha", "beta"]
            );
            assert_eq!(result.projects[1].chats, 9);
            assert_eq!(result.projects[1].person_chats, 8);
        }
    }
}

#[test]
fn insights_reflection_context_reserves_unused_signal_input_capacity_and_cancels() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let case = goldens().cases.remove(0);
    let period = period::resolve(&case.period, &work).unwrap();
    let history = history::read(&case.dataset, &period, true, &work).unwrap();
    let mut interruptions = Vec::new();
    interruptions.reserve_exact(100_000);
    let input = Inputs {
        interruptions: Some(&interruptions),
        ..Inputs::default()
    };
    let limited = Work {
        max_bytes: history.retained_bytes(&work).unwrap() + 1024,
        ..work
    };
    assert!(matches!(
        build(&history, &input, &limited),
        Err(Error::Work(WorkError::Budget))
    ));
    signal.store(true, Ordering::Relaxed);
    assert!(build(&history, &Inputs::default(), &work).is_err());
}

#[test]
fn insights_reflection_context_admits_shared_machine_label_copies_before_cloning() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut case = goldens()
        .cases
        .into_iter()
        .find(|case| case.name == "project-person-thresholds-ranking-and-headless")
        .unwrap();
    // One source name is shared by many valid chats. Input retention alone
    // cannot cover the separately owned machine label in each ContextChat.
    for source in &mut case.dataset.sources {
        source.node = "m".repeat(128 * 1024);
    }
    let period = period::resolve(&case.period, &work).unwrap();
    let history = history::read(&case.dataset, &period, true, &work).unwrap();
    assert_eq!(history.chats.len(), 42);
    let limited = Work {
        max_bytes: 2 * 1024 * 1024,
        ..work
    };
    assert!(matches!(
        budgets::workspace(&history, &limited),
        Err(Error::Work(WorkError::Budget))
    ));
    let input = Inputs::default();
    let core = prepare(&history, &work).unwrap();
    let ancestry = budgets::ancestry(&history, &core, &work).unwrap();
    let limited = Work {
        max_bytes: ancestry + limited.max_bytes,
        ..work
    };
    assert!(matches!(
        build(&history, &input, &limited),
        Err(Error::Work(WorkError::Budget))
    ));
}

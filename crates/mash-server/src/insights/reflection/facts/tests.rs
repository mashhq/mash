use super::*;
use crate::insights::reflection::{history, period};
use mash_protocol::{
    analytics::Dataset,
    insights::reflection::{LateSessions, Period},
};
use serde::Deserialize;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Cases {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    dataset: Dataset,
    period: Period,
    roots: Vec<[String; 4]>,
    copies: Vec<[String; 3]>,
    own: Vec<(String, String, usize)>,
    listed: Vec<[String; 2]>,
    repositories: Vec<(String, String, Option<String>)>,
    numbers: Numbers,
    late_sessions: LateSessions,
}

fn cases() -> Cases {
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
fn insights_reflection_copies_counts_calendar_and_repository_labels_match_original() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let cases = cases();
    assert_eq!(cases.cases.len(), 5);
    for case in cases.cases {
        let period = period::resolve(&case.period, &work).unwrap();
        let selected = history::read(&case.dataset, &period, true, &work).unwrap();
        let core = prepare(&selected, &work).unwrap();
        let roots: Vec<_> = core
            .lineage
            .roots
            .iter()
            .map(|((source, chat), (root_source, root_chat))| {
                [
                    source.to_string(),
                    chat.to_string(),
                    root_source.to_string(),
                    root_chat.to_string(),
                ]
            })
            .collect();
        assert_eq!(roots, case.roots, "{} roots", case.name);
        let copies: Vec<_> = core
            .lineage
            .copies
            .iter()
            .map(|(source, chat, message)| {
                [source.to_string(), chat.to_string(), message.to_string()]
            })
            .collect();
        assert_eq!(copies, case.copies, "{} copied identities", case.name);
        let own: Vec<_> = core
            .own
            .iter()
            .map(|((source, chat), count)| (source.to_string(), chat.to_string(), *count))
            .collect();
        assert_eq!(own, case.own, "{} own prompts", case.name);
        let listed: Vec<_> = core
            .listed
            .iter()
            .map(|(source, chat)| [source.to_string(), chat.to_string()])
            .collect();
        assert_eq!(listed, case.listed, "{} listed", case.name);
        let repositories: Vec<_> = core
            .repositories
            .iter()
            .map(|((source, chat), label)| (source.to_string(), chat.to_string(), label.clone()))
            .collect();
        assert_eq!(repositories, case.repositories, "{} labels", case.name);
        assert_eq!(
            serde_json::to_value(&core.numbers).unwrap(),
            serde_json::to_value(case.numbers).unwrap(),
            "{} numbers",
            case.name
        );
        let late = numbers::late_sessions(&selected, &core, &work).unwrap();
        assert_eq!(
            serde_json::to_value(late).unwrap(),
            serde_json::to_value(case.late_sessions).unwrap(),
            "{} late sessions",
            case.name
        );
        assert_eq!(core.retained_bytes == 0, selected.prompts.is_empty());
        for prompt in &selected.prompts {
            let key = (
                prompt.message.row.source_id.as_str(),
                prompt.message.row.chat_id.as_str(),
            );
            assert_eq!(
                core.lineage.root(prompt.message.row),
                core.lineage.roots.get(&key).copied().unwrap_or(key)
            );
        }
    }
}

#[test]
fn insights_reflection_counts_reserve_existing_history_before_workspace() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let case = cases().cases.remove(0);
    let period = period::resolve(&case.period, &work).unwrap();
    let selected = history::read(&case.dataset, &period, true, &work).unwrap();
    let limited = Work {
        max_bytes: selected.retained_bytes(&work).unwrap(),
        ..work
    };
    assert!(matches!(
        prepare(&selected, &limited),
        Err(Error::Work(WorkError::Budget))
    ));
    signal.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(prepare(&selected, &limited).is_err());
}

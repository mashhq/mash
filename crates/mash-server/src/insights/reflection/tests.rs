use super::*;
use mash_protocol::{analytics::Dataset, insights::reflection::Period};
use serde::Deserialize;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct PeriodCase {
    name: String,
    period: Period,
    identity: [String; 3],
    bounds_ms: (i64, i64),
    keys: Vec<String>,
    locals: Vec<Local>,
}
#[derive(Deserialize)]
struct Local {
    milliseconds: i64,
    fields: [i64; 7],
}
#[derive(Deserialize)]
struct Prompt {
    key: [String; 3],
    text: String,
    local: String,
}
#[derive(Deserialize)]
struct HistoryCase {
    exclude_subagents: bool,
    dataset: Dataset,
    period: Period,
    fingerprint: String,
    chats: Vec<[String; 2]>,
    messages: Vec<[String; 4]>,
    prompts: Vec<Prompt>,
    undated_messages: usize,
    subagent_chats_excluded: usize,
}
#[derive(Deserialize)]
struct Goldens {
    periods: Vec<PeriodCase>,
    histories: Vec<HistoryCase>,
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
fn insights_reflection_period_identity_keys_and_boundaries_match_original() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let cases = goldens();
    assert_eq!(cases.periods.len(), 11);
    for case in cases.periods {
        let resolved = period::resolve(&case.period, &work).unwrap();
        assert_eq!(resolved.original, case.period);
        assert_eq!(resolved.identity, case.identity, "{} identity", case.name);
        assert_eq!(resolved.bounds_ms, case.bounds_ms, "{} bounds", case.name);
        assert!(resolved.end_us > resolved.start_us);
        for expected in case.locals {
            let actual = resolved.local(expected.milliseconds).unwrap();
            assert_eq!(
                [
                    i64::from(actual.year()),
                    i64::from(actual.month()),
                    i64::from(actual.day()),
                    i64::from(actual.hour()),
                    i64::from(actual.minute()),
                    i64::from(actual.second()),
                    i64::from(actual.subsec_nanosecond() / 1000)
                ],
                expected.fields,
                "{} local",
                case.name
            );
        }
        let nodes = ["β".to_owned(), "alpha".to_owned(), "alpha".to_owned()];
        for (nodes, key) in [None, Some(&[][..]), Some(&nodes[..])]
            .into_iter()
            .zip(case.keys)
        {
            assert_eq!(
                resolved.key(nodes, &work).unwrap(),
                key,
                "{} paid key",
                case.name
            );
        }
    }
}

#[test]
fn insights_reflection_history_matches_original_dialogue_and_citations() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    for case in goldens().histories {
        let period = period::resolve(&case.period, &work).unwrap();
        let selected =
            history::read(&case.dataset, &period, case.exclude_subagents, &work).unwrap();
        assert!(std::ptr::eq(selected.dataset, &raw const case.dataset));
        assert!(std::ptr::eq(selected.period, &raw const period));
        assert!(selected.retained_bytes(&work).unwrap() > 512 * 1024);
        assert_eq!(selected.nodes.len(), 2);
        assert_eq!(
            selected
                .chats
                .keys()
                .map(|(s, c)| [(*s).to_owned(), (*c).to_owned()])
                .collect::<Vec<_>>(),
            case.chats
        );
        assert_eq!(
            selected
                .messages
                .iter()
                .map(|((s, c, m), row)| [
                    (*s).to_owned(),
                    (*c).to_owned(),
                    (*m).to_owned(),
                    row.content.to_owned()
                ])
                .collect::<Vec<_>>(),
            case.messages
        );
        assert_eq!(selected.prompts.len(), case.prompts.len());
        assert!(!selected.prompts.is_empty());
        for (actual, expected) in selected.prompts.iter().zip(case.prompts) {
            assert_eq!(
                [
                    &actual.message.row.source_id,
                    &actual.message.row.chat_id,
                    &actual.message.row.id
                ],
                expected.key.each_ref()
            );
            assert_eq!(actual.text, expected.text);
            let local = crate::insights::dates::parse(&expected.local)
                .unwrap()
                .instant();
            let expected_civil: jiff::civil::DateTime =
                expected.local.rsplit_once('+').unwrap().0.parse().unwrap();
            assert_eq!(actual.local, expected_civil);
            assert_eq!(
                period
                    .local(actual.message.row.created_at.unwrap())
                    .unwrap(),
                actual.local
            );
            assert!(local >= period.start_us && local < period.end_us);
        }
        assert_eq!(selected.undated_messages, case.undated_messages);
        assert_eq!(
            selected.subagent_chats_excluded,
            case.subagent_chats_excluded
        );
        assert_eq!(selected.fingerprint(&work).unwrap(), case.fingerprint);
        assert_eq!(
            selected
                .prompts_by_chat(&work)
                .unwrap()
                .values()
                .map(Vec::len)
                .sum::<usize>(),
            selected.prompts.len()
        );
    }
}

#[test]
fn insights_reflection_freshness_changes_only_with_selected_dialogue_and_project_identity() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let case = goldens().histories.remove(0);
    let period = period::resolve(&case.period, &work).unwrap();
    let fingerprint = |data: &Dataset| {
        history::read(data, &period, true, &work)
            .unwrap()
            .fingerprint(&work)
            .unwrap()
    };
    let mut changed = case.dataset.clone();
    changed.source_revision = "unrelated-new-revision".into();
    changed
        .messages
        .iter_mut()
        .find(|row| row.id == "extra-7")
        .unwrap()
        .content = "outside changed".into();
    assert_eq!(fingerprint(&changed), case.fingerprint);
    changed
        .messages
        .iter_mut()
        .find(|row| row.id == "extra-4")
        .unwrap()
        .dialogue_text = Some("new in-period dialogue".into());
    assert_ne!(fingerprint(&changed), case.fingerprint);
    let mut forgotten = case.dataset.clone();
    forgotten.messages.retain(|row| row.source_id != "a");
    forgotten.chats.retain(|row| row.source_id != "a");
    assert_ne!(fingerprint(&forgotten), case.fingerprint);
    let mut renamed = case.dataset.clone();
    renamed
        .chats
        .iter_mut()
        .find(|row| row.id == "chat")
        .unwrap()
        .project_name = Some("renamed".into());
    assert_ne!(fingerprint(&renamed), case.fingerprint);
}

#[test]
fn insights_reflection_period_and_history_refuse_invalid_or_unbounded_work() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let case = goldens().histories.remove(0);
    let mut period = case.period.clone();
    for (start, end, zone) in [
        ("2026-01-01", "2026-02-01T00:00:00Z", "UTC"),
        ("2026-01-01T00:00:00Z", "2028-01-01T00:00:00Z", "UTC"),
        ("2026-02-01T00:00:00Z", "2026-01-01T00:00:00Z", "UTC"),
        ("2026-01-01T00:00:00Z", "2026-02-01T00:00:00Z", "localtime"),
    ] {
        period.start = start.into();
        period.end = end.into();
        period.time_zone = zone.into();
        assert!(matches!(
            period::resolve(&period, &work),
            Err(Error::InvalidPeriod(_))
        ));
    }
    let period = period::resolve(&case.period, &work).unwrap();
    let mut invalid = case.dataset.clone();
    invalid.messages.push(invalid.messages[0].clone());
    assert!(matches!(
        history::read(&invalid, &period, true, &work),
        Err(Error::InvalidDataset(_))
    ));
    let mut huge = case.dataset.clone();
    huge.messages[0].content.reserve(1024 * 1024);
    work.max_bytes = 1024 * 1024;
    assert!(matches!(
        history::read(&huge, &period, true, &work),
        Err(Error::Work(topics::Error::Budget))
    ));
    let mut unknown_role = case.dataset.clone();
    unknown_role.messages[0].role =
        mash_model::role::Role::Other(String::with_capacity(1024 * 1024));
    assert!(matches!(
        history::read(&unknown_role, &period, true, &work),
        Err(Error::Work(topics::Error::Budget))
    ));
    signal.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(matches!(
        history::read(&case.dataset, &period, true, &work),
        Err(Error::Work(topics::Error::Cancelled))
    ));
    signal.store(false, std::sync::atomic::Ordering::Relaxed);
    work.deadline = Instant::now();
    assert!(matches!(
        period::resolve(&case.period, &work),
        Err(Error::Work(topics::Error::Deadline))
    ));
}

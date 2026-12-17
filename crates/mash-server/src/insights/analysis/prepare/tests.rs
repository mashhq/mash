use super::*;
use serde::Deserialize;
use serde_json::Value;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Case {
    name: String,
    dataset: Dataset,
    options: Options,
    result: Option<Value>,
    error: Option<String>,
}
#[derive(Deserialize)]
struct Goldens {
    cases: Vec<Case>,
}

fn cases() -> Vec<Case> {
    serde_json::from_str::<Goldens>(include_str!("stage_goldens.json"))
        .unwrap()
        .cases
}

fn work(cancelled: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled,
        max_bytes: 512 * 1024 * 1024,
    }
}

fn code(error: &Failure) -> &'static str {
    match error {
        Failure::InvalidDataset(message) => {
            assert_ne!(*message, "");
            "invalid_dataset"
        }
        Failure::UnknownSelection => "unknown_selection",
        Failure::InvalidOptions(message) => {
            assert_ne!(*message, "");
            "invalid_options"
        }
        Failure::AnalysisBudget(message) => {
            assert_ne!(*message, "");
            "analysis_budget"
        }
        Failure::Work(error) => match error {
            Error::Budget => "allocation_budget",
            Error::Deadline => "deadline",
            Error::Cancelled => "cancelled",
            Error::Invalid(message) => {
                assert_ne!(*message, "");
                "invalid"
            }
        },
    }
}

#[test]
fn insights_prepare_matches_frozen_python_stage_goldens() {
    let cancelled = AtomicBool::new(false);
    let cases = cases();
    assert!(cases.len() >= 35);
    for case in cases {
        let before = serde_json::to_value(&case.dataset).unwrap();
        match prepare(&case.dataset, &case.options, &work(&cancelled)) {
            Ok(actual) => {
                assert!(case.error.is_none(), "{} unexpectedly accepted", case.name);
                let expected: mash_protocol::insights::analysis_result::Result =
                    serde_json::from_value(case.result.unwrap()).unwrap();
                assert_eq!(
                    serde_json::to_value(actual.into_result()).unwrap(),
                    serde_json::to_value(expected).unwrap(),
                    "{}",
                    case.name
                );
            }
            Err(error) => assert_eq!(
                Some(code(&error)),
                case.error.as_deref(),
                "{}: {error:?}",
                case.name
            ),
        }
        assert_eq!(
            before,
            serde_json::to_value(&case.dataset).unwrap(),
            "input mutated: {}",
            case.name
        );
    }
}

#[test]
fn insights_prepare_identity_and_cross_source_joins_fail_closed() {
    let mut cases = cases();
    let base = cases.remove(0);
    let cancelled = AtomicBool::new(false);
    let check = |data: &Dataset| {
        assert!(matches!(
            prepare(data, &base.options, &work(&cancelled)),
            Err(Failure::InvalidDataset(_))
        ));
    };
    let mut data = base.dataset.clone();
    data.sources.push(data.sources[0].clone());
    check(&data);
    let mut data = base.dataset.clone();
    data.chats[0].source_id = "missing".to_owned();
    check(&data);
    let mut data = base.dataset.clone();
    data.messages[0].turn_id = Some(String::new());
    check(&data);
    let mut data = base.dataset.clone();
    data.messages[0].chat_id = "missing".to_owned();
    check(&data);
    let mut data = base.dataset.clone();
    data.messages[0].ordinal = data.messages[1].ordinal;
    check(&data);
    let mut data = base.dataset.clone();
    data.turns[0].chat_id = "missing".to_owned();
    check(&data);
}

#[test]
fn insights_prepare_checks_cancel_deadline_and_simultaneous_allocation() {
    let base = cases().remove(0);
    let cancelled = AtomicBool::new(true);
    assert!(matches!(
        prepare(&base.dataset, &base.options, &work(&cancelled)),
        Err(Failure::Work(Error::Cancelled))
    ));
    cancelled.store(false, std::sync::atomic::Ordering::Relaxed);
    let mut control = work(&cancelled);
    control.deadline = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
    assert!(matches!(
        prepare(&base.dataset, &base.options, &control),
        Err(Failure::Work(Error::Deadline))
    ));
    control.deadline = Instant::now() + Duration::from_secs(30);
    control.max_bytes = 16;
    assert!(matches!(
        prepare(&base.dataset, &base.options, &control),
        Err(Failure::Work(Error::Budget))
    ));
}

#[test]
fn insights_prepare_python_acknowledgement_allowlist_is_conservative() {
    let cancelled = AtomicBool::new(false);
    for text in [
        "okok",
        "YES!",
        "yeah, yes",
        "thank you",
        "okay…",
        "Sure!",
        "ok, sounds good",
        "Let's do it",
        "go ahead",
        "LGTM",
        "ſure",
        "o\u{212a}",
    ] {
        assert!(ack::is_ack(text, &work(&cancelled)).unwrap(), "{text}");
    }
    for text in [
        "yes, use PostgreSQL",
        "Use Rust",
        "no",
        "okay deployment failed",
        "sounds good, but use Rust",
        "go",
        "good",
        "",
        "...",
        "`yes`",
        "> yes",
        "yes()",
        "\"yes\"",
        "```\nyes\n```",
        "okokokx",
        "İ",
        "ﬆ",
    ] {
        assert!(!ack::is_ack(text, &work(&cancelled)).unwrap(), "{text}");
    }
}

#[test]
fn insights_prepare_notice_boundaries_fences_and_incomplete_blocks_survive() {
    let cancelled = AtomicBool::new(false);
    for (input, output, removed) in [
        (
            "<side-sessions-event>x</side-sessions-event>\ntext",
            "\ntext",
            1,
        ),
        ("[Request interrupted by user]\r\ntext", "\r\ntext", 1),
        ("[Request interrupted by user for tool use]", "", 1),
        (
            "<side-sessions-event>incomplete",
            "<side-sessions-event>incomplete",
            0,
        ),
        (
            "    <side-sessions-event>x</side-sessions-event>",
            "    <side-sessions-event>x</side-sessions-event>",
            0,
        ),
        (
            "```xml\n<side-sessions-event>x</side-sessions-event>\n```",
            "```xml\n<side-sessions-event>x</side-sessions-event>\n```",
            0,
        ),
        (
            "<side-sessions-event>\n<side-sessions-event>x</side-sessions-event>\n</side-sessions-event>",
            "<side-sessions-event>\n<side-sessions-event>x</side-sessions-event>\n</side-sessions-event>",
            0,
        ),
    ] {
        assert_eq!(
            notices::remove(input, &work(&cancelled)).unwrap(),
            (output.to_owned(), removed),
            "{input}"
        );
    }
}

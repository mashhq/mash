use super::*;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

fn fixture() -> (Dataset, Options) {
    let value: serde_json::Value =
        serde_json::from_str(include_str!("stage_goldens.json")).unwrap();
    let data = serde_json::from_value(value["cases"][0]["dataset"].clone()).unwrap();
    let mut options: Options =
        serde_json::from_value(value["cases"][0]["options"].clone()).unwrap();
    options.unit = Unit::Turn;
    (data, options)
}

#[test]
fn insights_prepare_context_amplification_is_admitted_before_allocation() {
    let (mut data, mut options) = fixture();
    for row in &mut data.messages {
        if row.turn_id.as_deref() == Some("t0") {
            row.content = "α".repeat(4000);
        }
    }
    let cancelled = AtomicBool::new(false);
    let mut control = Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: &cancelled,
        max_bytes: 512 * 1024 * 1024,
    };
    let baseline = footprint::input(&data, &options, &control).unwrap();
    let selected = select::select(&data, &options, &control).unwrap();
    let baseline = footprint::output(&selected, baseline, &control).unwrap();
    control.max_bytes = baseline + 40_000;
    // Same selected text is admitted without borrowed context. Unicode tails
    // are 4000 characters, not4000bytes; all copies need one aggregate bound.
    assert!(prepare(&data, &options, &control).is_ok());
    options.controls.acknowledgement_mode =
        mash_protocol::insights::analysis::AcknowledgementMode::Context;
    assert!(matches!(
        prepare(&data, &options, &control),
        Err(Failure::Work(Error::Budget))
    ));
    control.max_bytes = 512 * 1024 * 1024;
    let prepared = prepare(&data, &options, &control).unwrap();
    let acknowledged = prepared
        .units
        .iter()
        .find(|unit| unit.reference.turn_id.as_deref() == Some("t1"))
        .unwrap();
    assert_eq!(acknowledged.content.chars().count(), 4000 + 2 + 4);
    assert!(acknowledged.content.is_char_boundary(8000));
    assert_eq!(acknowledged.context_refs[0].turn_id.as_deref(), Some("t0"));
}

#[test]
fn insights_prepare_repeated_output_metadata_uses_aggregate_admission() {
    let (mut data, mut options) = fixture();
    for chat in &mut data.chats {
        chat.title = Some("title".repeat(16_000));
    }
    let cancelled = AtomicBool::new(false);
    let mut control = Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: &cancelled,
        max_bytes: 512 * 1024 * 1024,
    };
    control.max_bytes = footprint::input(&data, &options, &control).unwrap() + 2 * 1024 * 1024;
    assert!(matches!(
        prepare(&data, &options, &control),
        Err(Failure::Work(Error::Budget))
    ));
    options.unit = Unit::Chat;
    assert!(prepare(&data, &options, &control).is_ok());
}

#[test]
fn insights_prepare_execution_does_not_promote_descriptive_timezone_aliases() {
    let (data, mut options) = fixture();
    let cancelled = AtomicBool::new(false);
    let control = Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: &cancelled,
        max_bytes: 512 * 1024 * 1024,
    };
    for name in ["localtime", "posix/UTC", "right/UTC", "Mars/Olympus"] {
        options.time_zone = Some(name.to_owned());
        assert!(matches!(
            prepare(&data, &options, &control),
            Err(Failure::InvalidOptions(_))
        ));
    }
}

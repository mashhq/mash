use super::*;
use mash_protocol::insights::analysis::Options;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

#[derive(serde::Deserialize)]
struct Case {
    name: String,
    units: Vec<PreparedUnit>,
    members: Option<Vec<Member>>,
    weights: Vec<f64>,
    options: Options,
    categories: bool,
    expected: TopicQualification,
}

fn cases() -> Vec<Case> {
    serde_json::from_str(include_str!("oracles.json")).unwrap()
}

fn work(cancelled: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled,
        max_bytes: 1024 * 1024,
    }
}

#[test]
fn topic_qualification_matches_actual_python_source_and_project_coverage() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let cases = cases();
    assert_eq!(cases.len(), 15);
    for case in cases {
        let controls = &case.options.controls;
        let threshold = case.categories.then_some(controls.category_threshold);
        let result = if let Some(items) = &case.members {
            members(
                items,
                &case.weights,
                &controls.qualification,
                threshold,
                &work,
            )
        } else {
            prepared(
                &case.units,
                &case.weights,
                &controls.qualification,
                threshold,
                &work,
            )
        }
        .unwrap();
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            serde_json::to_value(case.expected).unwrap(),
            "{}",
            case.name
        );
    }
}

#[test]
fn topic_qualification_rejects_mismatched_nonfinite_and_over_budget_work() {
    let case = cases().remove(2);
    let cancelled = AtomicBool::new(false);
    let mut work = work(&cancelled);
    let settings = &case.options.controls.qualification;
    for weights in [&[1.0][..], &[f64::NAN; 4], &[f64::INFINITY; 4]] {
        assert!(matches!(
            prepared(&case.units, weights, settings, None, &work),
            Err(Error::Invalid(_))
        ));
    }
    let invalid = Qualification {
        min_units: 0,
        ..settings.clone()
    };
    assert!(matches!(
        prepared(&case.units, &case.weights, &invalid, None, &work),
        Err(Error::Invalid(_))
    ));
    work.max_bytes = 16;
    assert!(matches!(
        prepared(&case.units, &case.weights, settings, None, &work),
        Err(Error::Budget)
    ));
    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(matches!(
        prepared(&case.units, &case.weights, settings, None, &work),
        Err(Error::Cancelled)
    ));
    cancelled.store(false, std::sync::atomic::Ordering::Relaxed);
    work.deadline = Instant::now();
    assert!(matches!(
        prepared(&case.units, &case.weights, settings, None, &work),
        Err(Error::Deadline)
    ));
}

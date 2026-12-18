use super::*;
use mash_protocol::insights::analysis::Member;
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

#[test]
fn topic_signatures_preserve_python_rounding_json_escaping_and_reference_order() {
    #[derive(serde::Deserialize)]
    struct SignatureCase {
        references: Vec<UnitRef>,
        weights_bits: Vec<u64>,
        expected: String,
    }
    #[derive(serde::Deserialize)]
    struct Signatures {
        algorithm: String,
        cases: Vec<SignatureCase>,
    }
    let fixtures: Signatures = serde_json::from_str(include_str!("signatures.json")).unwrap();
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    assert_eq!(fixtures.cases.len(), 64);
    for (index, case) in fixtures.cases.into_iter().enumerate() {
        // JSON's ordinary float parser need not preserve an exact midpoint's
        // adjacent binary value. The oracle names the actual source input bits.
        let weights: Vec<_> = case.weights_bits.into_iter().map(f64::from_bits).collect();
        let value =
            signature(&fixtures.algorithm, case.references.iter(), &weights, &work).unwrap();
        assert_eq!(value, case.expected, "signature case {index}");
        let reversed: Vec<_> = case.references.into_iter().rev().collect();
        let weights: Vec<_> = weights.into_iter().rev().collect();
        assert_eq!(
            signature(&fixtures.algorithm, reversed.iter(), &weights, &work).unwrap(),
            value
        );
        assert!(matches!(
            signature("", reversed.iter(), &[f64::NAN; 4], &work),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            signature("", reversed.iter(), &[], &work),
            Err(Error::Invalid(_))
        ));
    }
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

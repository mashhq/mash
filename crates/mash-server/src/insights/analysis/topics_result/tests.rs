use super::*;
use mash_protocol::insights::analysis::Focus;
use serde::Deserialize;
use serde_json::Value;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Case {
    name: String,
    prepared: AnalysisResult,
    options: Options,
    expected: AnalysisResult,
}
#[derive(Deserialize)]
struct Goldens {
    cases: Vec<Case>,
}
fn cases() -> Vec<Case> {
    serde_json::from_str::<Goldens>(include_str!("goldens.json"))
        .unwrap()
        .cases
}
pub(super) fn prepared(result: AnalysisResult) -> Prepared {
    let AnalysisResult::Prepare {
        source_revision,
        scope,
        excluded_undated_messages,
        excluded_automated_messages,
        sources,
        warnings,
        unit,
        text,
        coverage,
        units,
        preparation_changes,
        guidance,
        acknowledgement_excluded,
    } = result
    else {
        panic!("a preparation fixture")
    };
    Prepared {
        source_revision,
        scope,
        excluded_undated_messages,
        excluded_automated_messages,
        sources,
        warnings,
        unit,
        text,
        coverage,
        units,
        preparation_changes,
        guidance,
        acknowledgement_excluded,
    }
}
pub(super) fn run() -> Run {
    Run {
        executed_at: "2026-12-17T00:00:00+00:00".to_owned(),
        id: "0123456789abcdef0123456789abcdef".to_owned(),
    }
}
pub(super) fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: 512 * 1024 * 1024,
    }
}
pub(super) fn compare(actual: &Value, expected: &Value, path: &str) {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => {
            assert_eq!(actual.len(), expected.len(), "keys at {path}");
            for (key, value) in expected {
                compare(&actual[key], value, &format!("{path}.{key}"));
            }
        }
        (Value::Array(actual), Value::Array(expected)) => {
            assert_eq!(actual.len(), expected.len(), "length at {path}");
            for (index, (a, e)) in actual.iter().zip(expected).enumerate() {
                compare(a, e, &format!("{path}[{index}]"));
            }
        }
        (Value::Number(actual), Value::Number(expected)) if expected.is_f64() => {
            let a = actual.as_f64().unwrap();
            let e = expected.as_f64().unwrap();
            assert!(
                (a - e).abs() <= 1e-12 * e.abs().max(1.0),
                "{path}: {a} differs from {e}"
            );
        }
        _ => assert_eq!(actual, expected, "{path}"),
    }
}

#[test]
fn insights_topic_results_match_actual_python_evidence_and_presented_charts() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let cases = cases();
    assert_eq!(cases.len(), 6);
    for case in cases {
        let mut result = lexical(prepared(case.prepared), case.options, run(), &work).unwrap();
        let AnalysisResult::Topics {
            provenance, charts, ..
        } = &mut result
        else {
            panic!("topics result")
        };
        assert!(
            charts.is_empty(),
            "the separate presentation pass owns charts"
        );
        assert_eq!(
            provenance.software["mash-server"],
            env!("CARGO_PKG_VERSION")
        );
        assert!(!provenance.software.contains_key("numpy"));
        assert!(!provenance.software.contains_key("scikit-learn"));
        assert!(provenance.algorithm.starts_with("mash-rust-topic-v1;"));
        provenance.software.insert(
            "mash-server".to_owned(),
            "checked-against-running-crate".to_owned(),
        );
        let mut core = case.expected.clone();
        let AnalysisResult::Topics { charts, .. } = &mut core else {
            panic!("expected topics")
        };
        charts.clear();
        compare(
            &serde_json::to_value(&result).unwrap(),
            &serde_json::to_value(core).unwrap(),
            &case.name,
        );
        let presented =
            super::super::presentation::with_presentation(&result, None, &work).unwrap();
        compare(
            &serde_json::to_value(presented).unwrap(),
            &serde_json::to_value(case.expected).unwrap(),
            &format!("{}.presented", case.name),
        );
    }
}

#[test]
fn insights_topic_results_refuse_unadmitted_or_mismatched_analysis() {
    let signal = AtomicBool::new(false);
    let mut budget = work(&signal);
    budget.max_bytes = 1;
    let case = cases().remove(0);
    assert!(matches!(
        lexical(prepared(case.prepared), case.options, run(), &budget),
        Err(Failure::Work(Error::Budget))
    ));
    let case = cases().remove(0);
    let mut input = prepared(case.prepared);
    input.units.clear();
    assert!(matches!(
        lexical(input, case.options, run(), &work(&signal)),
        Err(Failure::Empty)
    ));
    let case = cases().remove(0);
    let mut options = case.options;
    options.topic_count = GroupCount::default();
    assert!(matches!(
        lexical(prepared(case.prepared), options, run(), &work(&signal)),
        Err(Failure::AutomaticCount)
    ));
    let case = cases().remove(0);
    let mut options = case.options;
    options.topic_count = GroupCount::Fixed(0);
    assert!(matches!(
        lexical(prepared(case.prepared), options, run(), &work(&signal)),
        Err(Failure::Fit(DiscoverError::TopicCount { maximum })) if (1..=50).contains(&maximum)
    ));
    let case = cases().remove(0);
    let mut options = case.options;
    options.controls.focus = Some(Focus {
        description: "Synthetic semantic focus".to_owned(),
        min_similarity: 0.3,
    });
    assert!(matches!(
        lexical(prepared(case.prepared), options, run(), &work(&signal)),
        Err(Failure::Semantic)
    ));
    let case = cases().remove(0);
    let bad_run = Run {
        id: "not-a-run".to_owned(),
        ..run()
    };
    assert!(matches!(
        lexical(
            prepared(case.prepared),
            case.options,
            bad_run,
            &work(&signal)
        ),
        Err(Failure::Work(Error::Invalid(_)))
    ));
    let case = cases().remove(0);
    let mut expired = work(&signal);
    expired.deadline = Instant::now();
    assert!(matches!(
        lexical(prepared(case.prepared), case.options, run(), &expired),
        Err(Failure::Work(Error::Deadline))
    ));
    signal.store(true, std::sync::atomic::Ordering::Relaxed);
    let case = cases().remove(0);
    assert!(matches!(
        lexical(prepared(case.prepared), case.options, run(), &work(&signal)),
        Err(Failure::Work(Error::Cancelled))
    ));
}

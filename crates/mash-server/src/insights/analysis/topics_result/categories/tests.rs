use super::*;
use crate::insights::analysis::{presentation, topics::vocabulary};
use mash_protocol::insights::{Provenance as ResultProvenance, analysis::Provenance};
use serde::Deserialize;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
struct ErrorCase {
    code: String,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    prepared: AnalysisResult,
    options: Options,
    batch: EmbeddingBatch,
    batch_bits: Vec<Vec<u64>>,
    category_threshold_bits: u64,
    presentation: Option<mash_protocol::insights::analysis::AnalysisPresentation>,
    expected: Option<AnalysisResult>,
    error: Option<ErrorCase>,
}
#[derive(Deserialize)]
struct Goldens {
    cases: Vec<Case>,
}
fn cases() -> Vec<Case> {
    let mut cases = serde_json::from_str::<Goldens>(include_str!("goldens.json"))
        .unwrap()
        .cases;
    for case in &mut cases {
        for (vector, bits) in case.batch.vectors.iter_mut().zip(&case.batch_bits) {
            vector.values = bits.iter().copied().map(f64::from_bits).collect();
        }
        case.options.controls.category_threshold = f64::from_bits(case.category_threshold_bits);
    }
    cases
}
fn prepared(result: AnalysisResult) -> Prepared {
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
fn run() -> Run {
    Run {
        executed_at: "2026-12-17T00:00:00+00:00".to_owned(),
        id: "0123456789abcdef0123456789abcdef".to_owned(),
    }
}
fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: 512 * 1024 * 1024,
    }
}
fn identity(provenance: &mut Provenance) {
    assert_eq!(
        provenance.algorithm,
        "cosine-normalized;category-centroid-v1;equal-description-examples"
    );
    assert!(provenance.software.contains_key("numpy"));
    provenance.algorithm = ALGORITHM.to_owned();
    provenance.software = BTreeMap::from([(
        "mash-server".to_owned(),
        env!("CARGO_PKG_VERSION").to_owned(),
    )]);
}
fn normalize(expected: &mut AnalysisResult) {
    let AnalysisResult::Topics {
        provenance,
        charts,
        phases,
        ..
    } = expected
    else {
        panic!("topics")
    };
    identity(provenance);
    for chart in charts.values_mut() {
        let ResultProvenance::Analysis(provenance) = &mut chart.provenance else {
            panic!("analysis chart")
        };
        identity(provenance);
    }
    if let Some(phases) = phases {
        identity(&mut phases.provenance);
    }
}
fn compare(actual: &Value, expected: &Value, path: &str) {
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
fn insights_category_results_match_actual_python_full_evidence_and_charts() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let cases = cases();
    assert_eq!(cases.len(), 18);
    for case in cases {
        let actual = supplied(
            prepared(case.prepared),
            case.options,
            &case.batch,
            run(),
            &work,
        );
        if let Some(error) = case.error {
            match error.code.as_str() {
                "invalid_category" => assert!(matches!(
                    actual,
                    Err(Failure::Semantic(semantic::Error::InvalidCategory))
                )),
                "empty_analysis" => assert!(matches!(actual, Err(Failure::Empty))),
                other => panic!("unhandled reference error {other}"),
            }
            continue;
        }
        let actual = actual.unwrap_or_else(|error| panic!("{}: {error:?}", case.name));
        let mut expected = case.expected.unwrap();
        normalize(&mut expected);
        let mut core = expected.clone();
        let AnalysisResult::Topics { charts, phases, .. } = &mut core else {
            panic!("topics")
        };
        charts.clear();
        *phases = None;
        compare(
            &serde_json::to_value(&actual).unwrap(),
            &serde_json::to_value(core).unwrap(),
            &case.name,
        );
        let shown =
            presentation::with_presentation(&actual, case.presentation.as_ref(), &work).unwrap();
        compare(
            &serde_json::to_value(shown).unwrap(),
            &serde_json::to_value(expected).unwrap(),
            &format!("{}.presented", case.name),
        );
    }
}

#[test]
fn insights_category_results_refuse_deadline_cancellation_bad_run_and_aggregate_budget() {
    let signal = AtomicBool::new(false);
    for kind in ["budget", "deadline", "cancel", "run", "dimensions"] {
        signal.store(false, Ordering::Relaxed);
        let case = cases().remove(0);
        let mut input = prepared(case.prepared);
        let mut batch = case.batch;
        let mut run = run();
        let mut work = work(&signal);
        match kind {
            "budget" => {
                // Retained but unused numeric capacity must be charged before
                // identity joins, matrix allocation or result materialization.
                batch.vectors[0].values.reserve(100_000);
                work.max_bytes = 500_000;
            }
            "deadline" => work.deadline = Instant::now(),
            "cancel" => signal.store(true, Ordering::Relaxed),
            "run" => run.id = "invalid".to_owned(),
            "dimensions" => batch.vectors[0].values.pop().map(|_| ()).unwrap(),
            _ => unreachable!(),
        }
        input.warnings.push("kept source warning".to_owned());
        let result = supplied(input, case.options, &batch, run, &work);
        match kind {
            "budget" => assert!(matches!(result, Err(Failure::Work(Error::Budget)))),
            "deadline" => assert!(matches!(result, Err(Failure::Work(Error::Deadline)))),
            "cancel" => assert!(matches!(result, Err(Failure::Work(Error::Cancelled)))),
            "run" => assert!(matches!(result, Err(Failure::Work(Error::Invalid(_))))),
            "dimensions" => assert!(matches!(
                result,
                Err(Failure::Semantic(semantic::Error::InvalidEmbeddings(_)))
            )),
            _ => unreachable!(),
        }
    }
}

#[test]
fn insights_category_vocabulary_limits_preserve_discovery_pruning() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let contents: Vec<_> = (0..24)
        .map(|row| format!("orchard ubiquitous apple variety{row}"))
        .collect();
    assert!(matches!(
        vocabulary::with_limits(&contents, false, 2, 0.5, &work),
        Err(Error::Invalid("no_vocabulary"))
    ));
    let category = vocabulary::with_limits(&contents, false, 1, 1.0, &work).unwrap();
    assert!(category.words.iter().any(|word| word == "ubiquitous"));
    assert_eq!(category.matrix.rows, 24);
    assert!(matches!(
        vocabulary::with_limits(&contents, false, 0, 1.0, &work),
        Err(Error::Invalid(_))
    ));
}

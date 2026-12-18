use super::*;
use crate::insights::analysis::{
    presentation,
    topics_result::tests::{compare, prepared, run, work},
};
use serde::Deserialize;
use std::{sync::atomic::AtomicBool, time::Instant};
#[path = "ties.rs"]
mod ties;

#[derive(Deserialize)]
struct ErrorCase {
    code: String,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    prepared: AnalysisResult,
    options: Options,
    batch: Option<EmbeddingBatch>,
    expected: Option<AnalysisResult>,
    native_expected: Option<AnalysisResult>,
    error: Option<ErrorCase>,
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

#[test]
fn insights_focused_lexical_matches_actual_python_full_results_and_charts() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let cases = cases();
    assert_eq!(cases.len(), 18);
    let mut successes = 0;
    for case in cases {
        let actual = lexical(
            prepared(case.prepared),
            case.options,
            case.batch.as_ref(),
            run(),
            &work,
        );
        if let Some(error) = case.error {
            match error.code.as_str() {
                "empty_analysis" => assert!(
                    matches!(actual, Err(Failure::Empty)),
                    "{}: {actual:?}",
                    case.name
                ),
                "embeddings_required" => assert!(
                    matches!(
                        actual,
                        Err(Failure::Semantic(semantic::Error::EmbeddingsRequired))
                    ),
                    "{}: {actual:?}",
                    case.name
                ),
                "invalid_embeddings" => assert!(
                    matches!(
                        actual,
                        Err(Failure::Semantic(semantic::Error::InvalidEmbeddings(_)))
                    ),
                    "{}: {actual:?}",
                    case.name
                ),
                code => panic!("unhandled real Python error {code}: {}", case.name),
            }
            continue;
        }
        successes += 1;
        let mut actual = actual.unwrap_or_else(|error| panic!("{}: {error:?}", case.name));
        let AnalysisResult::Topics {
            provenance, charts, ..
        } = &mut actual
        else {
            panic!("topics")
        };
        assert!(charts.is_empty());
        assert!(provenance.request.controls.focus.is_some());
        assert!(provenance.algorithm.starts_with("mash-rust-topic-v1;"));
        assert!(!provenance.software.contains_key("numpy"));
        assert!(!provenance.software.contains_key("scikit-learn"));
        assert_eq!(
            provenance.software["mash-server"],
            env!("CARGO_PKG_VERSION")
        );
        provenance.software.insert(
            "mash-server".to_owned(),
            "checked-against-running-crate".to_owned(),
        );
        let mut expected = case.native_expected.unwrap();
        ties::apply(&case.name, &mut expected, &work);
        let mut core = expected.clone();
        let AnalysisResult::Topics { charts, .. } = &mut core else {
            panic!("topics")
        };
        charts.clear();
        compare(
            &serde_json::to_value(&actual).unwrap(),
            &serde_json::to_value(core).unwrap(),
            &case.name,
        );
        let presented = presentation::with_presentation(&actual, None, &work).unwrap();
        compare(
            &serde_json::to_value(presented).unwrap(),
            &serde_json::to_value(expected).unwrap(),
            &format!("{}.charts", case.name),
        );
        let AnalysisResult::Topics {
            provenance: original,
            ..
        } = case.expected.unwrap()
        else {
            panic!("raw Python expectation retained")
        };
        let AnalysisResult::Topics {
            provenance: native, ..
        } = actual
        else {
            panic!("native")
        };
        assert_eq!(native.input_fingerprint, original.input_fingerprint);
        assert_eq!(
            serde_json::to_value(native.request).unwrap(),
            serde_json::to_value(original.request).unwrap()
        );
        assert_eq!(native.embedding_recipe, original.embedding_recipe);
    }
    assert_eq!(successes, 10);
}

#[test]
fn insights_focused_lexical_empty_after_focus_skips_count_and_preserves_no_fit_identity() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut empty = cases()
        .into_iter()
        .find(|case| case.name == "nmf-exclude-all")
        .unwrap();
    empty.options.topic_count = mash_protocol::insights::analysis::GroupCount::default();
    let result = lexical(
        prepared(empty.prepared),
        empty.options,
        empty.batch.as_ref(),
        run(),
        &work,
    )
    .unwrap();
    let AnalysisResult::Topics {
        units,
        topics,
        provenance,
        coverage,
        focus_excluded,
        acknowledgement_excluded,
        warnings,
        ..
    } = result
    else {
        panic!("empty topics")
    };
    assert!(units.is_empty() && topics.is_empty());
    assert_eq!(coverage.analysed_units, 0);
    assert_eq!(coverage.unusable_units, 0);
    assert_eq!(focus_excluded.len(), 9);
    assert_eq!(acknowledgement_excluded.len(), 1);
    assert!(provenance.algorithm.ends_with(";no-fit;focus-excluded-all"));
    assert!(!provenance.software.contains_key("nalgebra"));
    assert_eq!(
        warnings.last().unwrap(),
        "No selected chats meet the semantic focus threshold."
    );
    let mut nonempty = cases().remove(0);
    nonempty.options.topic_count = mash_protocol::insights::analysis::GroupCount::default();
    assert!(matches!(
        lexical(
            prepared(nonempty.prepared),
            nonempty.options,
            nonempty.batch.as_ref(),
            run(),
            &work
        ),
        Err(Failure::Lexical(super::super::Failure::AutomaticCount))
    ));
}

#[test]
fn insights_focused_lexical_refuses_interruption_and_retained_batch_budget() {
    let signal = AtomicBool::new(false);
    for kind in ["budget", "deadline", "batch"] {
        let mut case = cases().remove(0);
        let mut work = work(&signal);
        match kind {
            "budget" => work.max_bytes = 1,
            "deadline" => work.deadline = Instant::now(),
            "batch" => {
                work.max_bytes = 1_000_000;
                case.batch.as_mut().unwrap().vectors[0]
                    .values
                    .reserve(200_000);
            }
            _ => panic!("test mode"),
        }
        let actual = lexical(
            prepared(case.prepared),
            case.options,
            case.batch.as_ref(),
            run(),
            &work,
        );
        assert!(
            matches!(actual, Err(Failure::Work(Error::Budget | Error::Deadline))),
            "{kind}: {actual:?}"
        );
    }
    let cancelled = AtomicBool::new(true);
    let case = cases().remove(0);
    assert!(matches!(
        lexical(
            prepared(case.prepared),
            case.options,
            case.batch.as_ref(),
            run(),
            &work(&cancelled)
        ),
        Err(Failure::Work(Error::Cancelled))
    ));
}

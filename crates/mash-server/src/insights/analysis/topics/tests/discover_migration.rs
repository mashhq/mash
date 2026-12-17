//! Captured Rust-engine regressions, explicitly not Python coefficient oracles.
use super::super::super::{initialize, nmf, support, vocabulary};
use super::super::objective;
use super::{Case, discover, fixtures, max_error, oracle, work};
use mash_protocol::insights::analysis::TopicAlgorithm;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;

#[derive(serde::Deserialize)]
struct Migration {
    provenance: String,
    engine: String,
    python_source_revision: String,
    cases: Vec<EngineCase>,
}
#[derive(serde::Deserialize)]
struct EngineCase {
    id: String,
    seed: u32,
    iterations: usize,
    row_indices: Vec<usize>,
    words: Vec<String>,
    weights: Vec<Vec<f64>>,
    components: Vec<Vec<f64>>,
    evidence: Vec<Vec<f64>>,
    raw_weights: Vec<Vec<f64>>,
    initial_w: Vec<Vec<f64>>,
    initial_h: Vec<Vec<f64>>,
    supported: Vec<bool>,
    python_supported: Vec<bool>,
    objective_delta_bounds: [f64; 2],
    rank_lower_bound: Option<f64>,
    rank_excess_upper: Option<f64>,
}

pub(super) fn is_migrated(case: &Case) -> bool {
    case.algorithm == TopicAlgorithm::Nmf
        && matches!(
            (case.id.as_str(), case.seed),
            ("removed_rows", 42) | ("min_df_at_20" | "max_df_at_10", 0 | 42)
        )
}

#[test]
fn five_symmetric_cases_follow_rust_v1_contract_not_python_coefficient_parity() {
    let migrated: Migration = serde_json::from_str(include_str!("discover_rust_v1.json")).unwrap();
    assert!(
        migrated
            .provenance
            .starts_with("Captured Rust outputs; NOT a Python oracle")
    );
    assert_eq!(migrated.engine, "mash-rust-topic-v1");
    assert_eq!(
        migrated.python_source_revision,
        "b65838daea1faebdd46723c224ceabb1b8950d48"
    );
    assert_eq!(migrated.cases.len(), 5);
    let originals = oracle();
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let mut seen = BTreeSet::new();
    for snapshot in migrated.cases {
        assert!(seen.insert((snapshot.id.clone(), snapshot.seed)));
        let case = originals
            .cases
            .iter()
            .find(|case| {
                case.id == snapshot.id
                    && case.seed == snapshot.seed
                    && case.algorithm == TopicAlgorithm::Nmf
            })
            .unwrap();
        assert!(is_migrated(case));
        let fit =
            discover::fit(&case.contents, case.algorithm, case.count, case.seed, &work).unwrap();
        assert_eq!(fit.engine, migrated.engine);
        assert!(
            fit.recipe
                .contains("nmf-randomized-lu-nalgebra0.35.0-nndsvda-cd500-v1")
        );
        assert!(fit.recipe.contains("feature-frequency-lexical-ties-v1"));
        assert_eq!(fit.row_indices, snapshot.row_indices);
        assert_eq!(fit.row_indices, *case.row_indices.as_ref().unwrap());
        assert_eq!(fit.words, snapshot.words);
        assert_eq!(fit.words, *case.words.as_ref().unwrap());
        assert_eq!(fit.iterations, snapshot.iterations);
        assert!(!fit.nmf_iteration_limit);
        assert!(max_error(&fit.weights, &snapshot.weights) < 1e-12);
        assert!(max_error(&fit.components, &snapshot.components) < 1e-11);
        assert!(max_error(&fit.evidence, &snapshot.evidence) < 1e-12);

        let vocabulary = vocabulary::build(&case.contents, false, &work).unwrap();
        let matrix = vocabulary
            .matrix
            .retained(&vocabulary.usable, &work)
            .unwrap();
        let raw = nmf::initialized(&matrix, case.count, case.seed, &work).unwrap();
        let original_matrix = case.matrix.as_ref().unwrap().matrix(&work);
        let control = nmf::initialized(&original_matrix, case.count, case.seed, &work).unwrap();
        // The identical-CSR control proves these changes are not lexical defects.
        assert_eq!(raw.weights.values, control.weights.values);
        assert_eq!(raw.components.values, control.components.values);
        assert_eq!(raw.violations, control.violations);
        assert_eq!(raw.iterations, snapshot.iterations);
        assert!(max_error(&raw.weights, &snapshot.raw_weights) < 1e-12);
        let (initial_w, initial_h) =
            initialize::factors(&matrix, case.count, case.seed, &work).unwrap();
        assert!(max_error(&initial_w, &snapshot.initial_w) < 1e-12);
        assert!(max_error(&initial_h, &snapshot.initial_h) < 1e-11);
        let ratio = raw.violations.last().unwrap() / raw.violations[0];
        assert!(ratio.is_finite() && ratio <= 1e-4);
        let mask = support::supported(&matrix, &raw.weights, &raw.components, &work).unwrap();
        assert_eq!(mask, snapshot.supported);
        let python_w = fixtures::dense(case.raw_w.as_ref().unwrap(), &work);
        let python_h = fixtures::dense(case.components.as_ref().unwrap(), &work);
        assert_eq!(
            support::supported(&original_matrix, &python_w, &python_h, &work).unwrap(),
            snapshot.python_supported
        );
        assert_eq!(mask, snapshot.python_supported);
        let actual_objective = objective(&original_matrix, &raw.weights, &raw.components);
        let python_objective = objective(&original_matrix, &python_w, &python_h);
        assert!(actual_objective.is_finite());
        let delta = actual_objective - python_objective;
        assert!(
            (snapshot.objective_delta_bounds[0]..=snapshot.objective_delta_bounds[1])
                .contains(&delta),
            "{} seed{} objective delta {delta:e}",
            case.id,
            case.seed
        );
        if let (Some(lower), Some(upper)) = (snapshot.rank_lower_bound, snapshot.rank_excess_upper)
        {
            assert!(actual_objective - lower < upper);
        }
    }
}

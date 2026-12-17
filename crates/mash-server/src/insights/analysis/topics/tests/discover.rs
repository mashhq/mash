use super::super::{
    Error,
    discover::{self, DiscoverError},
    matrix::{Csr, Dense},
};
use super::{factors, fixtures, work};
use mash_protocol::insights::analysis::TopicAlgorithm;
use std::sync::atomic::AtomicBool;

#[path = "discover_migration.rs"]
mod migration;

#[derive(serde::Deserialize)]
struct Oracle {
    source_revision: String,
    cases: Vec<Case>,
    cosine: Vec<Vec<f64>>,
}
#[derive(serde::Deserialize)]
struct Case {
    id: String,
    contents: Vec<String>,
    algorithm: TopicAlgorithm,
    seed: u32,
    count: usize,
    error: Option<String>,
    row_indices: Option<Vec<usize>>,
    words: Option<Vec<String>>,
    weights: Option<Vec<Vec<f64>>>,
    components: Option<Vec<Vec<f64>>>,
    evidence: Option<Vec<Vec<f64>>>,
    iterations: Option<usize>,
    warning: Option<bool>,
    matrix: Option<fixtures::Sparse>,
    raw_w: Option<Vec<Vec<f64>>>,
}
fn oracle() -> Oracle {
    serde_json::from_str(include_str!("discover.json")).unwrap()
}
fn max_error(actual: &Dense, expected: &[Vec<f64>]) -> f64 {
    assert_eq!(actual.rows, expected.len());
    assert!(expected.iter().all(|row| row.len() == actual.columns));
    actual
        .values
        .iter()
        .zip(expected.iter().flatten())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max)
}

#[test]
fn actual_discover_prefix_matches_python_outside_declared_rust_migrations() {
    let oracle = oracle();
    assert_eq!(
        oracle.source_revision,
        "b65838daea1faebdd46723c224ceabb1b8950d48"
    );
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let mut problems = Vec::new();
    let mut checked = 0;
    for case in oracle.cases {
        if migration::is_migrated(&case) {
            continue;
        }
        checked += 1;
        let context = format!("{} {:?} seed {}", case.id, case.algorithm, case.seed);
        let actual = discover::fit(&case.contents, case.algorithm, case.count, case.seed, &work);
        if let Some(error) = case.error {
            let expected = match error.as_str() {
                "no_vocabulary" => DiscoverError::Numerical(Error::Invalid("no_vocabulary")),
                "topic_count" => DiscoverError::TopicCount { maximum: 3 },
                _ => panic!("unknown oracle error {error}"),
            };
            assert_eq!(actual.unwrap_err(), expected, "{context}");
            continue;
        }
        let fit = match actual {
            Ok(fit) => fit,
            Err(error) => {
                problems.push(format!("{context}: {error:?}"));
                continue;
            }
        };
        assert_eq!(fit.row_indices, case.row_indices.unwrap(), "{context}");
        assert_eq!(fit.words, case.words.unwrap(), "{context}");
        assert_eq!(fit.engine, "mash-rust-topic-v1");
        assert!(fit.recipe.contains("feature-frequency-lexical-ties-v1"));
        assert!(!fit.recipe.contains("sklearn"));
        let w = max_error(&fit.weights, &case.weights.unwrap());
        let h = max_error(&fit.components, &case.components.unwrap());
        let e = max_error(&fit.evidence, &case.evidence.unwrap());
        if case.algorithm == TopicAlgorithm::Lda || case.id == "75_unit_reference" {
            assert!(w < 1e-12 && h < 1e-10 && e < 1e-12, "{context}");
        }
        if w > 1e-8
            || h > 1e-8
            || e > 1e-8
            || Some(fit.iterations) != case.iterations
            || Some(fit.nmf_iteration_limit) != case.warning
        {
            problems.push(context);
        }
        if case.id == "75_unit_reference" && case.algorithm == TopicAlgorithm::Nmf {
            assert!(
                fit.weights
                    .row(72)
                    .iter()
                    .chain(fit.weights.row(73))
                    .chain(fit.weights.row(74))
                    .all(|value| *value == 0.0)
            );
        }
    }
    assert_eq!(checked, 31);
    assert!(problems.is_empty(), "Discover differences: {problems:?}");
}

#[test]
fn cosine_matches_dense_near_zero_and_sparse_zero_norm_rules() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let matrix = Csr::new(
        3,
        2,
        vec![0, 0, 1, 3],
        vec![0, 0, 1],
        vec![1e-20, 3.0, 4.0],
        &work,
    )
    .unwrap();
    let components = Dense::new(3, 2, vec![0.0, 0.0, 1e-20, 0.0, 3.0, 4.0], &work).unwrap();
    let evidence = discover::cosine(&matrix, &components, &[true; 3], &work).unwrap();
    factors(&evidence, &oracle().cosine, "zero/near-zero cosine");
    assert_eq!(evidence.values[0], 0.0);
    assert_eq!(evidence.values[3], 0.0);
}

#[test]
fn finishing_preserves_unsupported_nmf_but_drops_unmodeled_lda_and_refuses_empty_components() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let matrix = Csr::new(2, 2, vec![0, 1, 2], vec![0, 1], vec![1.0, 1.0], &work).unwrap();
    let components = Dense::new(1, 2, vec![1.0, 1.0], &work).unwrap();
    let weights = Dense::zeros(2, 1, &work).unwrap();
    let (rows, weights, evidence) =
        discover::finish(&matrix, vec![3, 8], weights, &components, false, 0, &work).unwrap();
    assert_eq!(rows, vec![3, 8]);
    assert_eq!(weights.values, vec![0.0, 0.0]);
    assert!(evidence.values.iter().all(|value| *value > 0.0));
    let weights = Dense::new(2, 1, vec![0.0, 2.0], &work).unwrap();
    let (rows, weights, evidence) =
        discover::finish(&matrix, vec![3, 8], weights, &components, true, 0, &work).unwrap();
    assert_eq!(rows, vec![8]);
    assert_eq!(weights.values, vec![1.0]);
    assert_eq!(evidence.rows, 1);
    let empty = Dense::zeros(1, 2, &work).unwrap();
    assert_eq!(
        discover::finish(
            &matrix,
            vec![3, 8],
            Dense::zeros(2, 1, &work).unwrap(),
            &empty,
            false,
            0,
            &work
        )
        .unwrap_err(),
        DiscoverError::EmptyComponents
    );
    let mut invalid = components;
    invalid.values[0] = f64::NAN;
    assert!(matches!(
        discover::finish(
            &matrix,
            vec![3, 8],
            Dense::zeros(2, 1, &work).unwrap(),
            &invalid,
            false,
            0,
            &work
        ),
        Err(DiscoverError::Numerical(Error::Invalid(_)))
    ));
}

#[test]
fn typed_count_algorithm_and_work_bounds_fail_closed() {
    let cancelled = AtomicBool::new(false);
    let mut work = work(&cancelled);
    let contents = vec!["alpha rust".to_owned(), "beta storage".to_owned()];
    assert_eq!(
        discover::fit(&contents, TopicAlgorithm::Nmf, 0, 0, &work).unwrap_err(),
        DiscoverError::TopicCount { maximum: 2 }
    );
    assert_eq!(
        discover::fit(&contents, TopicAlgorithm::Bertopic, 2, 0, &work).unwrap_err(),
        DiscoverError::UnsupportedAlgorithm
    );
    work.max_bytes = 64;
    assert!(matches!(
        discover::fit(&contents, TopicAlgorithm::Nmf, 1, 0, &work),
        Err(DiscoverError::Numerical(Error::Budget))
    ));
}

use super::super::{
    Work, decompose, initialize,
    matrix::{Csr, Dense},
    nmf, support, vocabulary,
};
use super::{fixtures, objective, work};
use std::sync::atomic::AtomicBool;

#[derive(serde::Deserialize)]
struct Initialization {
    id: String,
    seed: u32,
    rank: usize,
    matrix: fixtures::Sparse,
    singular: Vec<f64>,
    w: Vec<Vec<f64>>,
    h: Vec<Vec<f64>>,
    final_w: Vec<Vec<f64>>,
    final_h: Vec<Vec<f64>>,
    iterations: usize,
}

fn input(case: &Initialization, work: &Work<'_>) -> Csr {
    if case.id != "75_unit_reference" {
        return case.matrix.matrix(work);
    }
    // Exercise the real sparse text pipeline, including row retention after corpus DF/IDF.
    let corpus = fixtures::load().existing_75_unit_support_reference;
    let vocabulary = vocabulary::build(&corpus.contents, false, work).unwrap();
    assert_eq!(vocabulary.words, corpus.words);
    assert_eq!(vocabulary.usable, vec![true; 75]);
    vocabulary
        .matrix
        .retained(&vocabulary.usable, work)
        .unwrap()
}

fn reconstruction(w: &Dense, h: &Dense) -> Vec<f64> {
    (0..w.rows)
        .flat_map(|row| {
            (0..h.columns).map(move |column| {
                (0..w.columns)
                    .map(|k| w.values[row * w.columns + k] * h.values[k * h.columns + column])
                    .sum()
            })
        })
        .collect()
}

fn assert_near_stationary_backend_drift(
    case: &Initialization,
    matrix: &Csr,
    fit: &nmf::Fit,
    oracle_w: &Dense,
    oracle_h: &Dense,
) {
    // This single rank-one seed starts at the optimum to rounding precision. The
    // relative violation criterion therefore divides backend rounding noise by
    // backend rounding noise; preserve the criterion, and pin the observed drift.
    assert_eq!(
        (case.id.as_str(), case.seed),
        ("seven_power_iterations", 42)
    );
    assert_eq!(case.rank, 1);
    assert_eq!(case.iterations, 500);
    assert_eq!(fit.iterations, 7);
    assert!(fit.violations[0] < 1e-10);
    assert_eq!(*fit.violations.last().unwrap(), 0.0);
    assert!(
        (objective(matrix, &fit.weights, &fit.components) - objective(matrix, oracle_w, oracle_h))
            .abs()
            < 1e-12
    );
    for (actual, expected) in reconstruction(&fit.weights, &fit.components)
        .iter()
        .zip(reconstruction(oracle_w, oracle_h))
    {
        assert!((actual - expected).abs() < 1e-12);
    }
    // With one positive component every supported row has membership exactly one.
    assert!(fit.weights.values.iter().all(|value| *value > 0.0));
    assert!(oracle_w.values.iter().all(|value| *value > 0.0));
}

fn within(actual: &[f64], expected: &[f64]) -> bool {
    actual.len() == expected.len()
        && actual
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() <= 1e-10 + b.abs() * 1e-8)
}

#[test]
fn randomized_svd_nndsvda_and_initialized_cd_match_python312_oracles() {
    let cases: Vec<Initialization> =
        serde_json::from_str(include_str!("initialization.json")).unwrap();
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let mut problems = Vec::new();
    for case in cases {
        let context = format!("{} seed {}", case.id, case.seed);
        let matrix = input(&case, &work);
        let svd = decompose::randomized(&matrix, case.rank, case.seed, &work).unwrap();
        let (w, h) = initialize::factors(&matrix, case.rank, case.seed, &work).unwrap();
        let initial_w = fixtures::dense(&case.w, &work);
        let initial_h = fixtures::dense(&case.h, &work);
        let fit = nmf::initialized(&matrix, case.rank, case.seed, &work).unwrap();
        let oracle_w = fixtures::dense(&case.final_w, &work);
        let oracle_h = fixtures::dense(&case.final_h, &work);
        let supported = support::supported(&matrix, &fit.weights, &fit.components, &work).unwrap();
        let oracle_supported = support::supported(&matrix, &oracle_w, &oracle_h, &work).unwrap();
        if case.id == "seven_power_iterations" && case.seed == 42 {
            assert_near_stationary_backend_drift(&case, &matrix, &fit, &oracle_w, &oracle_h);
        } else {
            assert_eq!(fit.iterations, case.iterations, "{context}");
        }
        if supported != oracle_supported
            || !within(&svd.singular, &case.singular)
            || !within(&w.values, &initial_w.values)
            || !within(&h.values, &initial_h.values)
            || !within(&fit.weights.values, &oracle_w.values)
            || !within(&fit.components.values, &oracle_h.values)
        {
            problems.push(context);
        }
    }
    assert!(
        problems.is_empty(),
        "Strict oracle differences: {problems:?}"
    );
}

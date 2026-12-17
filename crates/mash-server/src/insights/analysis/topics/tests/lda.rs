use super::super::{
    Error,
    lda::{batch, document, expectation, initialized},
    random::RandomState,
    vocabulary,
};
use super::{factors, fixtures, work};
use std::sync::atomic::AtomicBool;

#[derive(serde::Deserialize)]
struct Oracle {
    source_revision: String,
    streams: Vec<Stream>,
    expectation_inputs: Vec<Vec<f64>>,
    expectations: Vec<Vec<f64>>,
    estep_matrix: fixtures::Sparse,
    estep_components: Vec<Vec<f64>>,
    estep: Vec<Step>,
    words: Vec<String>,
    fits: Vec<Fit>,
}
#[derive(serde::Deserialize)]
struct Stream {
    seed: u32,
    gamma: Vec<f64>,
    mixed: Vec<[f64; 2]>,
    integers: Vec<u32>,
}
#[derive(serde::Deserialize)]
struct Step {
    seed: Option<u32>,
    gamma: Vec<Vec<f64>>,
    stats: Vec<Vec<f64>>,
}
#[derive(serde::Deserialize)]
struct Fit {
    id: String,
    matrix: fixtures::Sparse,
    rank: usize,
    seed: u32,
    iterations: usize,
    weights: Vec<Vec<f64>>,
    components: Vec<Vec<f64>>,
}

fn oracle() -> Oracle {
    serde_json::from_str(include_str!("lda.json")).unwrap()
}

#[test]
fn gamma_stream_and_dirichlet_expectations_match_pinned_python312() {
    let oracle = oracle();
    assert_eq!(
        oracle.source_revision,
        "b65838daea1faebdd46723c224ceabb1b8950d48"
    );
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    for stream in oracle.streams {
        let mut random = RandomState::new(stream.seed);
        for expected in stream.gamma {
            assert!((random.lda_gamma(&work).unwrap() - expected).abs() < 3e-15);
        }
        for [normal, gamma] in stream.mixed {
            assert!((random.normal(&work).unwrap() - normal).abs() < 3e-15);
            assert!((random.lda_gamma(&work).unwrap() - gamma).abs() < 3e-15);
        }
        for expected in stream.integers {
            assert_eq!(random.integer(), expected);
        }
    }
    let inputs = fixtures::dense(&oracle.expectation_inputs, &work);
    factors(
        &expectation::matrix(&inputs, &work).unwrap(),
        &oracle.expectations,
        "Dirichlet expectation",
    );
}

#[test]
fn sparse_document_updates_and_sufficient_statistics_match_python312() {
    let oracle = oracle();
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let matrix = oracle.estep_matrix.matrix(&work);
    let exp =
        expectation::matrix(&fixtures::dense(&oracle.estep_components, &work), &work).unwrap();
    for step in oracle.estep {
        let mut random = step.seed.map(RandomState::new);
        let (gamma, stats) =
            document::distribution(&matrix, &exp, random.as_mut(), true, &work).unwrap();
        factors(&gamma, &step.gamma, "document gamma");
        factors(&stats.unwrap(), &step.stats, "sufficient statistics");
    }
}

#[test]
fn batch_lda_count_pipeline_matches_one_two_and_fifty_pass_oracles() {
    let oracle = oracle();
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    for case in oracle.fits {
        let matrix = if case.id == "75_unit_reference" {
            let corpus = fixtures::load().existing_75_unit_support_reference;
            let vocabulary = vocabulary::build(&corpus.contents, true, &work).unwrap();
            assert_eq!(vocabulary.words, oracle.words);
            vocabulary
                .matrix
                .retained(&vocabulary.usable, &work)
                .unwrap()
        } else {
            case.matrix.matrix(&work)
        };
        let fit = if case.iterations == 50 {
            initialized(&matrix, case.rank, case.seed, &work)
        } else {
            batch(&matrix, case.rank, case.seed, case.iterations, &work)
        }
        .unwrap();
        let context = format!("{} seed {} passes {}", case.id, case.seed, case.iterations);
        assert_eq!(fit.iterations, case.iterations);
        factors(&fit.weights, &case.weights, &context);
        factors(&fit.components, &case.components, &context);
        let weight_error = fit
            .weights
            .values
            .iter()
            .zip(case.weights.iter().flatten())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        let component_error = fit
            .components
            .values
            .iter()
            .zip(case.components.iter().flatten())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max);
        eprintln!(
            "LDA_PARITY {context}: weights={weight_error:.17e} components={component_error:.17e}"
        );
        assert!(weight_error < 1e-12, "mixture drift: {context}");
        assert!(component_error < 1e-10, "component drift: {context}");
    }
}

#[test]
fn large_sparse_lda_obeys_memory_admission_and_in_flight_cancellation() {
    use super::super::matrix::{Csr, Dense};
    use std::sync::atomic::Ordering;
    use std::time::Duration;
    let cancelled = AtomicBool::new(false);
    let mut work = work(&cancelled);
    work.max_bytes = 64 * 1024 * 1024;
    let rows = 100_000;
    let columns = 20_000;
    let matrix = Csr::new(
        rows,
        columns,
        (0..=rows).map(|row| row * 2).collect(),
        (0..rows)
            .flat_map(|row| [row % columns, (row + 1) % columns])
            .collect(),
        vec![1.0; rows * 2],
        &work,
    )
    .unwrap();
    // A dense document/word copy would need 16GB and cannot fit this admission.
    let exp = Dense::new(2, columns, vec![0.5; 2 * columns], &work).unwrap();
    let (gamma, stats) = document::distribution(&matrix, &exp, None, true, &work).unwrap();
    assert_eq!((gamma.rows, gamma.columns), (rows, 2));
    assert!(
        gamma
            .values
            .iter()
            .all(|value| (*value - 1.5).abs() < 1e-12)
    );
    assert_eq!(stats.unwrap().values.len(), 2 * columns);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(10));
            cancelled.store(true, Ordering::Relaxed);
        });
        assert!(matches!(
            initialized(&matrix, 2, 42, &work),
            Err(Error::Cancelled)
        ));
    });
    cancelled.store(false, Ordering::Relaxed);
    work.max_bytes = 1024;
    assert!(matches!(
        initialized(&matrix, 2, 42, &work),
        Err(Error::Budget)
    ));
    assert!(matches!(
        initialized(&matrix, 0, 42, &work),
        Err(Error::Invalid(_))
    ));
}

use super::*;
mod bounds;
use serde::Deserialize;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct References {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    seed: u32,
    count: usize,
    max_iter: usize,
    tolerance: f64,
    input_bits: Vec<Vec<u64>>,
    shape: [usize; 2],
    initial_bits: Option<Vec<Vec<u64>>>,
    error: Option<serde_json::Value>,
    runs: Option<Vec<Run>>,
    selected_run: Option<usize>,
    effective_tolerance_bits: Option<u64>,
    #[serde(flatten)]
    result: Output,
}

#[derive(Debug, Deserialize, PartialEq)]
struct Output {
    #[serde(default)]
    labels: Vec<usize>,
    #[serde(default)]
    centers_bits: Vec<Vec<u64>>,
    #[serde(default)]
    inertia_bits: u64,
    #[serde(default)]
    iterations: usize,
}

#[derive(Deserialize)]
struct Run {
    indices: Option<Vec<usize>>,
    initial_centered_bits: Vec<Vec<u64>>,
    chosen_when_seen: bool,
    same_partition_as_previous_best: bool,
    #[serde(flatten)]
    result: Output,
}

#[derive(Debug, PartialEq)]
struct Captured {
    name: String,
    seed: u32,
    selected_run: usize,
    result: Output,
    runs: Vec<CapturedRun>,
}

#[derive(Debug, PartialEq)]
struct CapturedRun {
    indices: Option<Vec<usize>>,
    initial_centered_bits: Vec<Vec<u64>>,
    chosen_when_seen: bool,
    same_partition_as_previous_best: bool,
    result: Output,
}

fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: 64 * 1024 * 1024,
    }
}

fn dense(bits: &[Vec<u64>], shape: [usize; 2], work: &Work<'_>) -> Dense {
    let mut result = Dense::zeros(shape[0], shape[1], work).unwrap();
    result.values = bits
        .iter()
        .flatten()
        .map(|value| f64::from_bits(*value))
        .collect();
    result
}

fn bits(matrix: &Dense) -> Vec<Vec<u64>> {
    matrix
        .values
        .chunks(matrix.columns)
        .map(|row| row.iter().map(|value| value.to_bits()).collect())
        .collect()
}

fn output(fit: &Fitted) -> Output {
    Output {
        labels: fit.labels.clone(),
        centers_bits: bits(&fit.centers),
        inertia_bits: fit.inertia.to_bits(),
        iterations: fit.iterations,
    }
}

fn capture(case: &Case, work: &Work<'_>) -> Captured {
    let input = dense(&case.input_bits, case.shape, work);
    let initial = case
        .initial_bits
        .as_ref()
        .map(|bits| dense(bits, [case.count, case.shape[1]], work));
    let settings = Settings {
        runs: if initial.is_some() { 1 } else { 10 },
        max_iter: case.max_iter,
        tolerance: case.tolerance,
    };
    let result = fitted(
        &input,
        case.count,
        case.seed,
        settings,
        initial.as_ref(),
        work,
    )
    .unwrap();
    let mut state = Workspace::new(&input, case.count, work).unwrap();
    let tolerance = state.prepare(&input, case.tolerance, work).unwrap();
    assert_eq!(Some(tolerance.to_bits()), case.effective_tolerance_bits);
    if initial.is_none()
        && settings.max_iter == 300
        && settings.tolerance.to_bits() == 1e-4_f64.to_bits()
    {
        assert_eq!(
            output(&fit(&input, case.count, case.seed, work).unwrap()),
            output(&result)
        );
    }
    let mut random = RandomState::new(case.seed);
    let mut runs = Vec::new();
    let mut best = None;
    let mut selected_run = 0;
    for index in 0..settings.runs {
        state
            .initialize(initial.as_ref(), &mut random, work)
            .unwrap();
        let indices = initial.is_none().then(|| state.indices.clone());
        let initial_centered_bits = bits(&state.centers);
        let (inertia, iterations) =
            lloyd::run(&mut state, settings.max_iter, tolerance, work).unwrap();
        let same_partition_as_previous_best = best.is_some()
            && same_partition(&state.labels, &state.best_labels, &mut state.mapping, work).unwrap();
        let chosen = best.is_none_or(|old| inertia < old && !same_partition_as_previous_best);
        if chosen {
            state.best_labels.copy_from_slice(&state.labels);
            best = Some(inertia);
            selected_run = index;
        }
        let mut centers = state.centers.clone();
        for row in 0..centers.rows {
            for column in 0..centers.columns {
                centers.values[row * centers.columns + column] += state.mean[column];
            }
        }
        runs.push(CapturedRun {
            indices,
            initial_centered_bits,
            chosen_when_seen: chosen,
            same_partition_as_previous_best,
            result: Output {
                labels: state.labels.clone(),
                centers_bits: bits(&centers),
                inertia_bits: inertia.to_bits(),
                iterations,
            },
        });
    }
    assert_eq!(output(&result), runs[selected_run].result);
    Captured {
        name: case.name.clone(),
        seed: case.seed,
        selected_run,
        result: output(&result),
        runs,
    }
}

#[test]
fn kmeans_all_pinned_lloyd_runs() {
    let reference: References = serde_json::from_str(include_str!("sklearn_1_9_1.json")).unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut captured = Vec::new();
    assert_eq!(reference.cases.len(), 32);
    for case in reference.cases {
        if case.error.is_some() {
            let input = dense(&case.input_bits, case.shape, &work);
            assert!(matches!(
                fit(&input, case.count, case.seed, &work),
                Err(Error::Invalid(_))
            ));
            continue;
        }
        let actual = capture(&case, &work);
        let expected = Captured {
            name: case.name,
            seed: case.seed,
            selected_run: case.selected_run.unwrap(),
            result: case.result,
            runs: case
                .runs
                .unwrap()
                .into_iter()
                .map(|run| CapturedRun {
                    indices: run.indices,
                    initial_centered_bits: run.initial_centered_bits,
                    chosen_when_seen: run.chosen_when_seen,
                    same_partition_as_previous_best: run.same_partition_as_previous_best,
                    result: run.result,
                })
                .collect(),
        };
        assert_eq!(actual, expected);
        captured.push(actual);
    }
    assert_eq!(captured.len(), 28);
    assert_eq!(
        captured.iter().map(|case| case.runs.len()).sum::<usize>(),
        244
    );
}

#[test]
fn kmeans_work_bounds_and_signed_validation() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let mut input = Dense::zeros(4, 2, &work).unwrap();
    input
        .values
        .copy_from_slice(&[-2.0, 0.0, -1.0, 0.0, 1.0, 0.0, 2.0, 0.0]);
    let expected = fit(&input, 2, 0, &work).unwrap();
    assert_eq!(expected.labels, [1, 1, 0, 0]);
    assert_eq!(expected.centers.values, [1.5, 0.0, -1.5, 0.0]);
    assert_eq!(expected.inertia, 1.0);
    assert_eq!(
        RECIPE,
        "mash-rust-kmeans-v1;greedy-kmeans++;mt19937;lloyd;init10;max_iter300;tol1e-4"
    );
    let admitted = workspace::bytes(&input, 2).unwrap();
    work.max_bytes = admitted - 1;
    assert!(matches!(fit(&input, 2, 0, &work), Err(Error::Budget)));
    work.max_bytes = admitted;
    assert!(fit(&input, 2, 0, &work).is_ok());
    signal.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(matches!(fit(&input, 2, 0, &work), Err(Error::Cancelled)));
    signal.store(false, std::sync::atomic::Ordering::Relaxed);
    work.deadline = Instant::now();
    assert!(matches!(fit(&input, 2, 0, &work), Err(Error::Deadline)));
    work.deadline = Instant::now() + Duration::from_secs(30);
    input.values[0] = f64::NAN;
    assert!(matches!(fit(&input, 2, 0, &work), Err(Error::Invalid(_))));
}

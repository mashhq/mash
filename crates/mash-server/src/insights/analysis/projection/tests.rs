use super::*;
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
    rows: usize,
    dimensions: usize,
    input_bits: Vec<Vec<u64>>,
    coordinate_bits: Vec<Vec<u64>>,
    projection: Projection,
    comparison: Comparison,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Comparison {
    Skip,
    Coordinates,
    Gram,
    Variance,
}

fn work(signal: &AtomicBool, bytes: usize) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: bytes,
    }
}

fn near(actual: f64, expected: f64, tolerance: f64, name: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{name}: {actual:?} != {expected:?}; tolerance {tolerance:?}"
    );
}

#[test]
fn insights_pca_matches_pinned_python_geometry_and_exact_edge_metadata() {
    let references: References = serde_json::from_str(include_str!("oracles.json")).unwrap();
    let signal = AtomicBool::new(false);
    for case in references.cases {
        let input = Dense {
            rows: case.rows,
            columns: case.dimensions,
            values: case
                .input_bits
                .iter()
                .flatten()
                .map(|bits| f64::from_bits(*bits))
                .collect(),
        };
        let original: Vec<_> = input.values.iter().map(|value| value.to_bits()).collect();
        let (actual, settings) =
            pca(&input, case.projection.seed, &work(&signal, 1 << 20)).unwrap();
        assert_eq!((actual.rows, actual.columns), (case.rows, 2));
        assert_eq!(settings.method, case.projection.method);
        assert_eq!(settings.seed, case.projection.seed);
        assert_eq!(settings.fitted, case.projection.fitted);
        assert_eq!(settings.reason, case.projection.reason);
        assert_eq!(settings.perplexity, case.projection.perplexity);
        assert_eq!(
            input
                .values
                .iter()
                .map(|value| value.to_bits())
                .collect::<Vec<_>>(),
            original
        );
        assert!(actual.values.iter().all(|value| value.is_finite()));
        let expected: Vec<_> = case
            .coordinate_bits
            .iter()
            .flatten()
            .map(|bits| f64::from_bits(*bits))
            .collect();
        let scale = expected.iter().map(|value| value.abs()).fold(0.0, f64::max);
        let tolerance = scale * 1e-9;
        match case.comparison {
            Comparison::Skip => assert!(actual.values.iter().all(|value| value.to_bits() == 0)),
            Comparison::Coordinates => {
                for (value, reference) in actual.values.iter().zip(&expected) {
                    near(*value, *reference, tolerance, &case.name);
                }
            }
            Comparison::Gram => {
                for left in 0..case.rows {
                    for right in 0..case.rows {
                        let product = actual
                            .row(left)
                            .iter()
                            .zip(actual.row(right))
                            .map(|(a, b)| a * b)
                            .sum();
                        let reference = (0..2)
                            .map(|i| expected[left * 2 + i] * expected[right * 2 + i])
                            .sum();
                        near(product, reference, scale * scale * 1e-9, &case.name);
                    }
                }
            }
            Comparison::Variance => {
                // Equal singular values straddle the two-component cutoff:
                // any orthogonal plane in this isotropic 3D space is valid.
                for component in 0..2 {
                    let energy = (0..case.rows)
                        .map(|row| actual.row(row)[component].powi(2))
                        .sum();
                    let reference = (0..case.rows)
                        .map(|row| expected[row * 2 + component].powi(2))
                        .sum();
                    near(energy, reference, 1e-9, &case.name);
                    for pair in 0..3 {
                        near(
                            actual.row(pair * 2)[component] + actual.row(pair * 2 + 1)[component],
                            0.0,
                            1e-9,
                            &case.name,
                        );
                    }
                }
                let cross = (0..case.rows)
                    .map(|row| actual.row(row)[0] * actual.row(row)[1])
                    .sum();
                near(cross, 0.0, 1e-9, &case.name);
            }
        }
        if case.dimensions == 1 {
            assert!((0..case.rows).all(|row| actual.row(row)[1].to_bits() == 0));
        }
    }
    assert!(RECIPE.contains("nalgebra0.35"));
}

#[test]
fn insights_pca_checks_bounds_shapes_finiteness_and_cancellation() {
    let signal = AtomicBool::new(false);
    let input = Dense {
        rows: 2,
        columns: 2,
        values: vec![-1.0, 2.0, 3.0, 1.0],
    };
    let bound = input.values.capacity() * 8 + input.rows * 2 * 8;
    assert!(matches!(
        pca(&input, 0, &work(&signal, bound)),
        Err(Error::Budget)
    ));
    let cancelled = AtomicBool::new(true);
    assert!(matches!(
        pca(&input, 0, &work(&cancelled, 1 << 20)),
        Err(Error::Cancelled)
    ));
    let expired = Work {
        deadline: Instant::now(),
        ..work(&signal, 1 << 20)
    };
    assert!(matches!(pca(&input, 0, &expired), Err(Error::Deadline)));
    let malformed = Dense {
        rows: 2,
        columns: 2,
        values: vec![1.0],
    };
    assert!(matches!(
        pca(&malformed, 0, &work(&signal, 1 << 20)),
        Err(Error::Invalid(_))
    ));
    for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let malformed = Dense {
            rows: 2,
            columns: 1,
            values: vec![0.0, invalid],
        };
        assert!(matches!(
            pca(&malformed, 0, &work(&signal, 1 << 20)),
            Err(Error::Invalid(_))
        ));
    }
    assert!(matches!(footprint(usize::MAX, 2, 0), Err(Error::Budget)));
    let identical = Dense {
        rows: 2,
        columns: 2,
        values: vec![1.0; 4],
    };
    let (_, settings) = pca(&identical, 7, &work(&signal, bound)).unwrap();
    assert_eq!(
        settings.reason,
        Some(ProjectionReason::InsufficientVariation)
    );
    let (_, first) = pca(&input, 0, &work(&signal, 1 << 20)).unwrap();
    let (a, _) = pca(&input, 1, &work(&signal, 1 << 20)).unwrap();
    let (b, second) = pca(&input, 42, &work(&signal, 1 << 20)).unwrap();
    assert_eq!(a.values, b.values);
    assert_ne!(first.seed, second.seed);
}

#[test]
#[ignore = "bounded real-shape timing measurement, run explicitly"]
fn insights_pca_realistic_shape_timing_and_limit_measurement() {
    let signal = AtomicBool::new(false);
    let context = work(&signal, 512 * 1024 * 1024);
    let (rows, columns) = (512, 384);
    let mut input = Dense::zeros(rows, columns, &context).unwrap();
    let mut state = 42_u64;
    for row in 0..rows {
        for column in 0..columns {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            let high = u32::try_from(state >> 32).unwrap();
            input.values[row * columns + column] = f64::from(high) / f64::from(u32::MAX) - 0.5;
        }
        let norm = input
            .row(row)
            .iter()
            .map(|value| value * value)
            .sum::<f64>()
            .sqrt();
        for value in &mut input.values[row * columns..(row + 1) * columns] {
            *value /= norm;
        }
    }
    let admitted = footprint(rows, columns, input.values.capacity()).unwrap();
    let started = Instant::now();
    let (result, settings) = pca(&input, 42, &context).unwrap();
    eprintln!(
        "PCA {rows}x{columns}: {:?}; conservative live bytes={admitted}; recipe={RECIPE}",
        started.elapsed()
    );
    assert!(settings.fitted);
    assert_eq!(result.values.len(), rows * 2);
    assert!(result.values.iter().all(|value| value.is_finite()));
    let refused = footprint(10_000, 1536, 10_000 * 1536).unwrap();
    assert!(matches!(context.allocation(refused), Err(Error::Budget)));
    eprintln!("PCA 10000x1536: refused before allocation; conservative live bytes={refused}");
}

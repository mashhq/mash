//! Offline Python3.12/sklearn1.9.1 oracle comparisons; no Python runtime in Rust tests.
mod discover;
mod fixtures;
mod initialization;
mod lda;
use super::{
    Error, Work,
    matrix::{Csr, Dense},
    nmf, support, unicode, vocabulary,
};

#[test]
fn legacy_numpy_randomstate_integer_and_cached_normal_streams_match_seeds() {
    #[derive(serde::Deserialize)]
    struct Stream {
        seed: u32,
        integers: Vec<u32>,
        normals: Vec<f64>,
    }
    let streams: Vec<Stream> = serde_json::from_str(include_str!("tests/random.json")).unwrap();
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    for stream in streams {
        let mut rng = super::random::RandomState::new(stream.seed);
        for expected in stream.integers {
            assert_eq!(rng.integer(), expected);
        }
        let mut rng = super::random::RandomState::new(stream.seed);
        for expected in stream.normals {
            let actual = rng.normal(&work).unwrap();
            assert!(
                (actual - expected).abs() <= 2e-15,
                "seed {}: {actual:.17e} != {expected:.17e}",
                stream.seed
            );
        }
    }
}
use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

fn work(cancelled: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled,
        max_bytes: 512 * 1024 * 1024,
    }
}

fn close(actual: f64, expected: f64, context: &str) {
    let tolerance = 1e-10 + expected.abs() * 1e-8;
    assert!(
        (actual - expected).abs() <= tolerance,
        "{context}: {actual:.17e} != {expected:.17e}"
    );
}

fn factors(actual: &Dense, expected: &[Vec<f64>], context: &str) {
    assert_eq!(actual.rows, expected.len());
    for (row, values) in expected.iter().enumerate() {
        assert_eq!(actual.columns, values.len());
        for (a, b) in actual.row(row).iter().zip(values) {
            close(*a, *b, context);
        }
    }
}

fn sparse(actual: &Csr, expected: &Csr, context: &str) {
    assert_eq!(
        (actual.rows, actual.columns),
        (expected.rows, expected.columns)
    );
    for row in 0..actual.rows {
        let a: BTreeMap<_, _> = actual.row(row).collect();
        let b: BTreeMap<_, _> = expected.row(row).collect();
        assert_eq!(
            a.keys().collect::<Vec<_>>(),
            b.keys().collect::<Vec<_>>(),
            "{context}, row {row}"
        );
        for (key, value) in a {
            close(value, b[&key], context);
        }
    }
}

fn objective(matrix: &Csr, w: &Dense, h: &Dense) -> f64 {
    let mut total = 0.0;
    for row in 0..matrix.rows {
        let entries: BTreeMap<_, _> = matrix.row(row).collect();
        for column in 0..matrix.columns {
            let fitted: f64 = (0..w.columns)
                .map(|k| w.values[row * w.columns + k] * h.values[k * h.columns + column])
                .sum();
            total += (entries.get(&column).copied().unwrap_or(0.0) - fitted).powi(2);
        }
    }
    total / 2.0
}

#[test]
fn vocabulary_matches_python312_count_tfidf_and_document_frequency_boundaries() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    for case in fixtures::load().vocabulary {
        for expected in case.results {
            let actual = vocabulary::build(&case.contents, expected.counts, &work);
            if let Some(error) = expected.error {
                assert_eq!(error.code, "no_vocabulary");
                assert!(
                    matches!(actual, Err(Error::Invalid("no_vocabulary"))),
                    "{}",
                    case.id
                );
                continue;
            }
            let actual = actual.unwrap();
            assert_eq!(actual.words, expected.words.unwrap(), "{}", case.id);
            assert_eq!(actual.usable, expected.usable.unwrap(), "{}", case.id);
            let retained = actual.matrix.retained(&actual.usable, &work).unwrap();
            assert_eq!(
                retained.rows,
                actual.usable.iter().filter(|keep| **keep).count()
            );
            for row in 0..retained.rows {
                assert!(retained.row(row).next().is_some());
            }
            sparse(
                &actual.matrix,
                &expected.matrix.unwrap().matrix(&work),
                &case.id,
            );
        }
    }
}

#[test]
fn cyclic_coordinate_descent_matches_supplied_factor_oracles_including_500_iteration_limit() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    for case in fixtures::load().coordinate_descent {
        let matrix = case.matrix.matrix(&work);
        for expected in case.fits {
            let fit = nmf::fit(
                &matrix,
                fixtures::dense(&case.initial_w, &work),
                fixtures::dense(&case.initial_h, &work),
                expected.max_iter,
                expected.tol,
                &work,
            )
            .unwrap();
            assert_eq!(fit.iterations, expected.n_iter, "{}", case.id);
            factors(&fit.weights, &expected.w, &case.id);
            factors(&fit.components, &expected.h, &case.id);
            close(
                objective(&matrix, &fit.weights, &fit.components),
                expected.half_squared_error,
                &case.id,
            );
            for (actual, sweep) in fit
                .violations
                .iter()
                .zip(&case.first_two_projected_gradient_sweeps)
            {
                close(*actual, sweep.total, &case.id);
            }
            assert_eq!(
                support::supported(&matrix, &fit.weights, &fit.components, &work).unwrap(),
                expected.supported,
                "{}",
                case.id
            );
        }
    }
}

#[test]
fn row_support_is_scale_invariant_and_preserves_existing_75_unit_outliers() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let fixtures = fixtures::load();
    for case in fixtures.row_support {
        assert_eq!(
            support::supported(
                &case.matrix.matrix(&work),
                &fixtures::dense(&case.w, &work),
                &fixtures::dense(&case.h, &work),
                &work
            )
            .unwrap(),
            case.supported
        );
    }
    let corpus = fixtures.existing_75_unit_support_reference;
    let vocabulary = vocabulary::build(&corpus.contents, false, &work).unwrap();
    assert_eq!(vocabulary.words, corpus.words);
    sparse(
        &vocabulary.matrix,
        &corpus.matrix.matrix(&work),
        "75 unit TFIDF",
    );
    for fit in corpus.fits {
        let supported = support::supported(
            &vocabulary.matrix,
            &fixtures::dense(&fit.w, &work),
            &fixtures::dense(&fit.h, &work),
            &work,
        )
        .unwrap();
        assert_eq!(supported, fit.supported);
        assert_eq!(
            supported
                .iter()
                .enumerate()
                .filter(|(_, supported)| !*supported)
                .map(|(i, _)| i.to_string())
                .collect::<Vec<_>>(),
            fit.unclassified_ids
        );
    }
}

#[test]
fn normalization_matches_every_python312_unicode15_scalar() {
    #[derive(serde::Deserialize)]
    struct Unicode {
        unicode_version: String,
        nfkd_without_combining: Vec<(u32, String)>,
    }
    let oracle: Unicode =
        serde_json::from_str(include_str!("tests/unicode15_normalization.json")).unwrap();
    assert_eq!(oracle.unicode_version, "15.0.0");
    let changes: BTreeMap<_, _> = oracle.nfkd_without_combining.into_iter().collect();
    let casefold: BTreeMap<u32, String> =
        serde_json::from_str::<Vec<(u32, String)>>(include_str!("tests/unicode15_casefold.json"))
            .unwrap()
            .into_iter()
            .collect();
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let mut actual = String::new();
    for code in 0..=0x0010_ffff {
        let Some(value) = char::from_u32(code) else {
            continue;
        };
        actual.clear();
        unicode::stripped(value, &mut actual);
        assert_eq!(
            actual,
            changes
                .get(&code)
                .cloned()
                .unwrap_or_else(|| value.to_string()),
            "U+{code:04X}"
        );
        assert_eq!(
            unicode::casefold(&value.to_string(), &work).unwrap(),
            casefold
                .get(&code)
                .cloned()
                .unwrap_or_else(|| value.to_string()),
            "casefold U+{code:04X}"
        );
    }
    assert_eq!(
        unicode::casefold("Straße İΣς \u{212a} ﬃ", &work).unwrap(),
        "strasse i\u{307}σσ k ffi"
    );
    assert_eq!(
        unicode::prepare("ΟΣ ΟΣΑ AΣ' Σ İ \u{212a} 𐐀", &work).unwrap(),
        "ος οσα aς' σ i k 𐐨"
    );
    assert_eq!(
        unicode::lower("ΟΣ ΟΣΑ İ Café 𐐀", &work).unwrap(),
        "ος οσα i\u{307} café 𐐨"
    );
    assert!(unicode::word('²'));
    assert_ne!(unicode::alnum_ranges(), []);
    assert_eq!(unicode::simple_lower('İ'), 'i');
    assert_eq!(unicode::simple_lower('Σ'), 'σ');
    assert!(!unicode::word('\u{0301}'));
    assert!(!unicode::word('\u{1c89}')); // Assigned after Unicode15.
}

#[test]
fn invalid_shapes_nonfinite_data_budget_deadline_and_cancellation_fail_closed() {
    let cancelled = AtomicBool::new(false);
    let mut work = work(&cancelled);
    assert!(Csr::new(1, 2, vec![0, 2], vec![0, 0], vec![1.0, 2.0], &work).is_err());
    assert!(Csr::new(1, 2, vec![0, 2], vec![0], vec![1.0], &work).is_err());
    assert!(Dense::new(1, 1, vec![f64::NAN], &work).is_err());
    assert_eq!(work.elements(usize::MAX, 2), Err(Error::Budget));
    work.max_bytes = 4;
    assert!(matches!(Dense::zeros(1, 1, &work), Err(Error::Budget)));
    work.deadline = Instant::now();
    assert_eq!(work.check(), Err(Error::Deadline));
    assert!(matches!(
        vocabulary::build(&["rust storage".into()], false, &work),
        Err(Error::Deadline)
    ));
    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(work.check(), Err(Error::Cancelled));
    assert!(matches!(
        vocabulary::build(&["rust storage".into()], false, &work),
        Err(Error::Cancelled)
    ));
    assert!(matches!(
        Csr::new(1, 1, vec![0, 1], vec![0], vec![1.0], &work),
        Err(Error::Cancelled)
    ));
}

#[test]
fn vocabulary_feature_cap_has_explicit_lexical_ties_and_exact_python_fixture_values() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let tokens: Vec<_> = (0..20_001).map(|i| format!("lex{i:05}")).collect();
    let contents = vec![tokens.join(" ")];
    let mut expected = tokens.clone();
    expected.extend(
        tokens
            .windows(2)
            .map(|pair| format!("{} {}", pair[0], pair[1])),
    );
    expected.sort();
    expected.truncate(20_000);
    for counts in [true, false] {
        let actual = vocabulary::build(&contents, counts, &work).unwrap();
        assert_eq!(actual.words, expected);
        assert_eq!(actual.matrix.values.len(), 20_000);
        for value in actual.matrix.values {
            close(
                value,
                if counts {
                    1.0
                } else {
                    1.0 / 20_000.0_f64.sqrt()
                },
                "feature cap",
            );
        }
    }
}

#[test]
fn sparse_scale_keeps_100000_by_20000_input_below_64mb_work_budget() {
    let cancelled = AtomicBool::new(false);
    let mut work = work(&cancelled);
    work.max_bytes = 64 * 1024 * 1024;
    let rows = 100_000;
    let columns = 20_000;
    assert_eq!(work.elements(rows, columns), Err(Error::Budget));
    let matrix = Csr::new(
        rows,
        columns,
        (0..=rows).collect(),
        (0..rows).map(|i| i % columns).collect(),
        vec![1.0; rows],
        &work,
    )
    .unwrap();
    let w = Dense::new(rows, 2, vec![0.1; rows * 2], &work).unwrap();
    let h = Dense::new(2, columns, vec![0.2; columns * 2], &work).unwrap();
    let fit = nmf::fit(&matrix, w, h, 2, 1e-4, &work).unwrap();
    assert!(fit.iterations <= 2);
    assert!(
        fit.weights
            .values
            .iter()
            .all(|value| value.is_finite() && *value >= 0.0)
    );
    assert!(
        support::supported(&matrix, &fit.weights, &fit.components, &work)
            .unwrap()
            .iter()
            .all(|supported| *supported)
    );
}

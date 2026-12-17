use super::*;
use serde::Deserialize;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Goldens {
    cases: Vec<Case>,
    sums: Vec<Sum>,
}
#[derive(Deserialize)]
struct Sum {
    inputs: Vec<u64>,
    result: u64,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    scores: Vec<f64>,
    words: Vec<String>,
    contents: Vec<String>,
    controls: Controls,
    components: Vec<Vec<f64>>,
    mixtures: Vec<Vec<f64>>,
    ranked: Vec<Vec<usize>>,
    keywords: Vec<String>,
    measured: Vec<TopicTerm>,
    labels: Vec<String>,
    broad: Vec<bool>,
}

fn matrix(rows: &[Vec<f64>], work: &Work<'_>) -> Dense {
    Dense::new(
        rows.len(),
        rows.first().map_or(0, Vec::len),
        rows.iter().flatten().copied().collect(),
        work,
    )
    .unwrap()
}

#[test]
fn insights_terms_match_actual_python_display_oracles_without_mutating_fits() {
    let goldens: Goldens = serde_json::from_str(include_str!("goldens.json")).unwrap();
    let cancelled = AtomicBool::new(false);
    let work = Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: &cancelled,
        max_bytes: 64 * 1024 * 1024,
    };
    for case in goldens.sums {
        let inputs: Vec<_> = case
            .inputs
            .iter()
            .map(|bits| f64::from_bits(*bits))
            .collect();
        assert_eq!(sum::sum(&inputs, &work).unwrap().to_bits(), case.result);
    }
    for case in goldens.cases {
        for (limit, expected) in [0, 1, 2, 25].into_iter().zip(&case.ranked) {
            assert_eq!(
                ranked_terms(
                    &case.scores,
                    &case.words,
                    &case.contents,
                    &case.controls,
                    limit,
                    &work
                )
                .unwrap(),
                *expected,
                "{} limit{limit}",
                case.name
            );
        }
        let (keywords, measured) = terms(
            &case.scores,
            &case.words,
            &case.contents,
            &case.controls,
            &work,
        )
        .unwrap();
        assert_eq!(keywords, case.keywords, "{} keywords", case.name);
        assert_eq!(
            measured.len(),
            case.measured.len(),
            "{} measured",
            case.name
        );
        for (actual, expected) in measured.iter().zip(&case.measured) {
            assert_eq!(actual.term, expected.term);
            assert!(
                (actual.weight - expected.weight).abs() <= 1e-14,
                "{} {} weight",
                case.name,
                actual.term
            );
        }
        let components = matrix(&case.components, &work);
        let before = components.values.clone();
        assert_eq!(
            distinctive_labels(
                &components,
                &case.words,
                &case.contents,
                &case.controls,
                &work
            )
            .unwrap(),
            case.labels,
            "{} labels",
            case.name
        );
        assert_eq!(components.values, before);
        let mixtures = matrix(&case.mixtures, &work);
        assert_eq!(
            broad_topics(&mixtures, &work).unwrap(),
            case.broad,
            "{} broad",
            case.name
        );
    }
}

#[test]
fn insights_terms_refuse_invalid_shapes_numbers_and_unadmitted_work() {
    let cancelled = AtomicBool::new(false);
    let mut work = Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: &cancelled,
        max_bytes: 64 * 1024 * 1024,
    };
    let controls = Controls::default();
    let words = vec!["apple".to_owned(), "chart".to_owned()];
    for scores in [
        vec![1.0],
        vec![f64::NAN, 1.0],
        vec![f64::INFINITY, 1.0],
        vec![-1.0, 1.0],
    ] {
        assert!(ranked_terms(&scores, &words, &[], &controls, 25, &work).is_err());
    }
    let malformed = Dense {
        rows: 2,
        columns: 2,
        values: vec![1.0],
    };
    assert!(distinctive_labels(&malformed, &words, &[], &controls, &work).is_err());
    assert!(broad_topics(&malformed, &work).is_err());
    work.max_bytes = 1;
    assert_eq!(
        ranked_terms(&[1.0, 2.0], &words, &[], &controls, 25, &work),
        Err(Error::Budget)
    );
    work.max_bytes = 64 * 1024 * 1024;
    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(
        ranked_terms(&[1.0, 2.0], &words, &[], &controls, 25, &work),
        Err(Error::Cancelled)
    );
    cancelled.store(false, std::sync::atomic::Ordering::Relaxed);
    work.deadline = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
    assert_eq!(
        ranked_terms(&[1.0, 2.0], &words, &[], &controls, 25, &work),
        Err(Error::Deadline)
    );
}

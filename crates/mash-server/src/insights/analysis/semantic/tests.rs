use super::*;
use mash_protocol::insights::analysis_result::Result as AnalysisResult;
use serde::Deserialize;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Cases {
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    input: AnalysisResult,
    options: Options,
    batch: Option<EmbeddingBatch>,
    batch_bits: Option<Vec<Vec<u64>>>,
    focus_bits: Option<u64>,
    expected: Option<Expected>,
    error: Option<String>,
}
#[derive(Deserialize)]
struct Expected {
    prepared: AnalysisResult,
    vectors: Vec<Vec<f64>>,
    guidance: Vec<Row>,
    excluded: Vec<FocusExcluded>,
    centers: Vec<Vec<f64>>,
    scores: Vec<Vec<f64>>,
}
#[derive(Deserialize)]
struct Row {
    key: String,
    values: Vec<f64>,
}
fn work(cancelled: &AtomicBool) -> Work<'_> {
    Work {
        cancelled,
        deadline: Instant::now() + Duration::from_secs(30),
        max_bytes: 256 * 1024 * 1024,
    }
}
fn cases() -> Vec<Case> {
    let mut cases = serde_json::from_str::<Cases>(include_str!("goldens.json"))
        .unwrap()
        .cases;
    // Test the numerical kernel on the identical original IEEE inputs. The
    // production JSON codec is unchanged and separately covered by wire tests.
    for case in &mut cases {
        if let (Some(batch), Some(rows)) = (&mut case.batch, &case.batch_bits) {
            assert_eq!(batch.vectors.len(), rows.len());
            for (vector, bits) in batch.vectors.iter_mut().zip(rows) {
                assert_eq!(vector.values.len(), bits.len());
                for (value, bits) in vector.values.iter_mut().zip(bits) {
                    *value = f64::from_bits(*bits);
                }
            }
        }
        if let (Some(focus), Some(bits)) = (&mut case.options.controls.focus, case.focus_bits) {
            focus.min_similarity = f64::from_bits(bits);
        }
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
        panic!("synthetic prepared result required")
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
fn code(error: &Error) -> &'static str {
    match error {
        Error::EmbeddingsRequired => "embeddings_required",
        Error::InvalidEmbeddings(_) => "invalid_embeddings",
        Error::InvalidCategory => "invalid_category",
        Error::MissingGuidance => "missing_guidance",
        Error::Work(_) => "work",
    }
}
fn equal_row(actual: &[f64], expected: &[f64], name: &str) {
    assert_eq!(actual.len(), expected.len(), "{name} dimensions");
    for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        assert!(
            actual.is_finite() && (actual - expected).abs() <= 1e-14 * expected.abs().max(1.0),
            "{name}[{index}] {actual:?} != {expected:?}"
        );
    }
}
fn equal_matrix(actual: &Dense, expected: &[Vec<f64>], name: &str) {
    assert_eq!(actual.rows, expected.len(), "{name} rows");
    for (index, row) in expected.iter().enumerate() {
        equal_row(actual.row(index), row, name);
    }
}

#[test]
fn insights_semantic_matches_actual_numpy_identity_focus_centroids_and_scores() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    for case in cases() {
        let before = serde_json::to_value(&case.input).unwrap();
        let batch_before = serde_json::to_value(&case.batch).unwrap();
        let actual = (|| -> Result<_> {
            let input = inputs(
                prepared(case.input.clone()),
                &case.options,
                case.batch.as_ref(),
                &work,
            )?;
            let centers = category_vectors(&case.options, &input.guidance, &work)?;
            let scores = category_scores(&input, &centers, &work)?;
            Ok((input, centers, scores))
        })();
        if let Some(expected) = case.expected {
            let (actual, centers, scores) =
                actual.unwrap_or_else(|error| panic!("{} {error:?}", case.name));
            equal_matrix(&actual.vectors, &expected.vectors, &case.name);
            equal_matrix(&centers, &expected.centers, &case.name);
            equal_matrix(&scores, &expected.scores, &case.name);
            assert_eq!(
                actual.guidance.keys,
                expected
                    .guidance
                    .iter()
                    .map(|row| row.key.clone())
                    .collect::<Vec<_>>(),
                "{} guidance order",
                case.name
            );
            for row in expected.guidance {
                equal_row(
                    actual.guidance.get(&row.key).unwrap(),
                    &row.values,
                    &case.name,
                );
            }
            assert_eq!(
                actual.excluded.len(),
                expected.excluded.len(),
                "{} excluded order/cardinality",
                case.name
            );
            for (actual, expected) in actual.excluded.iter().zip(&expected.excluded) {
                assert_eq!(
                    serde_json::to_value(&actual.member).unwrap(),
                    serde_json::to_value(&expected.member).unwrap(),
                    "{} excluded source member",
                    case.name
                );
                equal_row(&[actual.similarity], &[expected.similarity], &case.name);
            }
            assert_eq!(
                serde_json::to_value(actual.prepared.into_result()).unwrap(),
                serde_json::to_value(expected.prepared).unwrap(),
                "{} coverage/source metadata",
                case.name
            );
        } else {
            let Err(error) = actual else {
                panic!("{} expected {}", case.name, case.error.unwrap());
            };
            assert_eq!(
                code(&error),
                case.error.as_deref().unwrap(),
                "{}",
                case.name
            );
        }
        assert_eq!(before, serde_json::to_value(case.input).unwrap());
        assert_eq!(batch_before, serde_json::to_value(case.batch).unwrap());
    }
}

#[test]
fn insights_semantic_refuses_nonfinite_missing_guidance_and_admits_before_allocating() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut case = cases().remove(0);
        case.batch.as_mut().unwrap().vectors[0].values[0] = value;
        assert!(matches!(
            inputs(
                prepared(case.input),
                &case.options,
                case.batch.as_ref(),
                &work
            ),
            Err(Error::InvalidEmbeddings(_))
        ));
    }
    for dimensions in [0, 65_537] {
        let mut case = cases().remove(0);
        case.batch.as_mut().unwrap().dimensions = dimensions;
        assert!(matches!(
            inputs(
                prepared(case.input),
                &case.options,
                case.batch.as_ref(),
                &work
            ),
            Err(Error::InvalidEmbeddings(_))
        ));
    }
    let mut case = cases().remove(0);
    case.options.controls.focus = Some(mash_protocol::insights::analysis::Focus {
        description: "focus".into(),
        min_similarity: 0.35,
    });
    assert!(matches!(
        inputs(
            prepared(case.input),
            &case.options,
            case.batch.as_ref(),
            &work
        ),
        Err(Error::MissingGuidance)
    ));
    let case = cases().remove(0);
    let tiny = Work {
        max_bytes: 1,
        ..work
    };
    assert!(matches!(
        inputs(
            prepared(case.input),
            &case.options,
            case.batch.as_ref(),
            &tiny
        ),
        Err(Error::Work(topics::Error::Budget))
    ));
    let case = cases().remove(0);
    let cancelled = AtomicBool::new(true);
    let stopped = Work {
        cancelled: &cancelled,
        max_bytes: usize::MAX,
        ..tiny
    };
    assert!(matches!(
        inputs(
            prepared(case.input),
            &case.options,
            case.batch.as_ref(),
            &stopped
        ),
        Err(Error::Work(topics::Error::Cancelled))
    ));
    let case = cases().remove(0);
    let active = AtomicBool::new(false);
    let expired = Work {
        cancelled: &active,
        deadline: Instant::now().checked_sub(Duration::from_secs(1)).unwrap(),
        ..stopped
    };
    assert!(matches!(
        inputs(
            prepared(case.input),
            &case.options,
            case.batch.as_ref(),
            &expired
        ),
        Err(Error::Work(topics::Error::Deadline))
    ));
}

#[test]
fn insights_semantic_accounts_numeric_storage_without_decimal_expansion() {
    let cancelled = AtomicBool::new(false);
    let work = Work {
        max_bytes: 16 * 1024 * 1024,
        ..work(&cancelled)
    };
    let mut case = cases().remove(0);
    let mut source = prepared(case.input);
    let original = source.units[0].clone();
    source.units.clear();
    let batch = case.batch.as_mut().unwrap();
    batch.vectors.clear();
    batch.dimensions = 384;
    for index in 0..500 {
        let mut unit = original.clone();
        unit.fingerprint = format!("unit-{index}");
        unit.reference.chat_id = format!("chat-{index}");
        batch
            .vectors
            .push(mash_protocol::insights::analysis::EmbeddingVector {
                fingerprint: unit.fingerprint.clone(),
                values: vec![0.123_456_789_012_345_66; 384],
            });
        source.units.push(unit);
    }
    source.coverage.selected_units = 500;
    source.coverage.eligible_units = 500;
    source.coverage.attempted_units = 500;
    let result = inputs(source, &case.options, Some(batch), &work).unwrap();
    assert_eq!(result.vectors.rows, 500);
    assert!(result.vectors.values.iter().all(|value| value.is_finite()));
    // Capacity is real owned storage even if few elements are populated.
    let mut case = cases().remove(0);
    case.batch.as_mut().unwrap().vectors[0]
        .values
        .reserve(2_100_000);
    assert!(matches!(
        inputs(
            prepared(case.input),
            &case.options,
            case.batch.as_ref(),
            &work
        ),
        Err(Error::Work(topics::Error::Budget))
    ));
}

use super::*;
mod bounds;
mod coordinates;
use crate::insights::analysis::qualification;
use mash_protocol::insights::analysis::{EmbeddingBatch, GroupCount};
use serde::Deserialize;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct ErrorCase {
    code: String,
    message: String,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    prepared: AnalysisResult,
    options: Options,
    batch: Option<EmbeddingBatch>,
    batch_bits: Option<Vec<Vec<u64>>>,
    normalized_bits: Option<Vec<Vec<u64>>>,
    expected: Option<AnalysisResult>,
    error: Option<ErrorCase>,
    coordinates_bits: Option<Vec<[u64; 2]>>,
    focus_similarity_bits: Option<Vec<u64>>,
}
#[derive(Deserialize)]
struct Goldens {
    cases: Vec<Case>,
}

fn cases() -> Vec<Case> {
    let mut cases = serde_json::from_str::<Goldens>(include_str!("goldens.json"))
        .unwrap()
        .cases;
    for case in &mut cases {
        if let Some(batch) = &mut case.batch {
            for (vector, bits) in batch
                .vectors
                .iter_mut()
                .zip(case.batch_bits.as_ref().unwrap())
            {
                vector.values = bits.iter().copied().map(f64::from_bits).collect();
            }
        }
        if let Some(AnalysisResult::Clusters {
            membership,
            focus_excluded,
            ..
        }) = &mut case.expected
        {
            for (member, bits) in membership
                .iter_mut()
                .zip(case.coordinates_bits.as_ref().unwrap())
            {
                member.x = Some(f64::from_bits(bits[0]));
                member.y = Some(f64::from_bits(bits[1]));
            }
            for (member, bits) in focus_excluded
                .iter_mut()
                .zip(case.focus_similarity_bits.as_ref().unwrap())
            {
                member.similarity = f64::from_bits(*bits);
            }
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
        panic!("prepared fixture")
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
fn run() -> Run {
    Run {
        executed_at: "2026-12-17T00:00:00+00:00".to_owned(),
        id: "0123456789abcdef0123456789abcdef".to_owned(),
    }
}
fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: 512 * 1024 * 1024,
    }
}

fn code(error: &Failure) -> &'static str {
    match error {
        Failure::EmbeddingsRequired | Failure::Semantic(semantic::Error::EmbeddingsRequired) => {
            "embeddings_required"
        }
        Failure::Empty => "empty_analysis",
        Failure::GroupCount { maximum } => {
            assert!(*maximum <= 50);
            "group_count"
        }
        Failure::TooManyGroups => "group_count",
        Failure::ClusterSize => "cluster_size",
        Failure::Semantic(semantic::Error::InvalidEmbeddings(message)) => {
            assert_ne!(message, &"");
            "invalid_embeddings"
        }
        Failure::Semantic(semantic::Error::Work(error)) | Failure::Work(error) => match error {
            Error::Budget => "analysis_budget",
            Error::Cancelled => "cancelled",
            Error::Deadline => "analysis_timeout",
            Error::Invalid(_) => "invalid_request",
        },
        Failure::Unsupported => "unsupported",
        Failure::Semantic(_) => "semantic_error",
    }
}

fn migrate_identity(expected: &mut AnalysisResult, actual: &AnalysisResult, work: &Work<'_>) {
    let AnalysisResult::Clusters {
        provenance,
        clusters,
        membership,
        charts,
        projection,
        ..
    } = expected
    else {
        panic!("clusters")
    };
    let AnalysisResult::Clusters {
        provenance: measured,
        ..
    } = actual
    else {
        panic!("clusters")
    };
    assert_eq!(
        charts.keys().map(String::as_str).collect::<Vec<_>>(),
        ["groups", "map", "summary"]
    );
    let original = provenance.algorithm.split_once(";projection=").unwrap().0;
    let native = measured.algorithm.split_once(";projection=").unwrap().0;
    assert!(matches!(
        provenance.software.get("scikit-learn").map(String::as_str),
        Some("1.9.1")
    ));
    assert!(matches!(
        provenance.software.get("numpy").map(String::as_str),
        Some("2.5.5")
    ));
    assert_eq!(
        measured.algorithm,
        format!(
            "{native};projection=pca;{};labels=grouped-tfidf-sublinear-unicode-1-2gram-20000-english-conversational-v1-stopwords",
            projection::RECIPE
        )
    );
    if matches!(provenance.request.group_count, GroupCount::Fixed(_)) {
        assert_eq!(original, "kmeans-normalized;n_init=10;max_iter=300");
        assert_eq!(
            native,
            format!(
                "{};input=normalized",
                crate::insights::analysis::kmeans::RECIPE
            )
        );
    } else {
        let settings = original
            .strip_prefix("hdbscan-euclidean-normalized;")
            .unwrap();
        assert_eq!(
            native,
            format!(
                "{};input=normalized;{settings}",
                crate::insights::analysis::density::RECIPE
            )
        );
    }
    for cluster in clusters {
        let members: Vec<_> = membership
            .iter()
            .filter(|member| member.cluster_id.as_deref() == Some(&cluster.id))
            .collect();
        let weights = vec![1.0; members.len()];
        assert_eq!(
            cluster.signature.as_ref().unwrap(),
            &qualification::signature(
                original,
                members.iter().map(|member| &member.reference),
                &weights,
                work
            )
            .unwrap()
        );
        cluster.signature = Some(
            qualification::signature(
                native,
                members.iter().map(|member| &member.reference),
                &weights,
                work,
            )
            .unwrap(),
        );
    }
    provenance.algorithm.clone_from(&measured.algorithm);
    let mut software = std::collections::BTreeMap::from([(
        "mash-server".to_owned(),
        env!("CARGO_PKG_VERSION").to_owned(),
    )]);
    if projection.fitted {
        software.insert("nalgebra".to_owned(), "0.35.0".to_owned());
    }
    assert_eq!(measured.software, software);
    provenance.software = software;
    // Complete original chart objects remain untouched in the golden file;
    // the parent's separate genuine cluster presentation owns their comparison.
    charts.clear();
}

#[test]
fn native_clusters_actual_python_full_fit_reference() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut successful = 0;
    let cases = cases();
    assert_eq!(cases.len(), 24);
    for case in cases {
        if let Some(expected_bits) = &case.normalized_bits {
            let inputs = semantic::inputs(
                prepared(case.prepared.clone()),
                &case.options,
                case.batch.as_ref(),
                &work,
            )
            .unwrap();
            let bits: Vec<Vec<_>> = inputs
                .vectors
                .values
                .chunks(inputs.vectors.columns)
                .map(|row| row.iter().map(|value| value.to_bits()).collect())
                .collect();
            assert_eq!(&bits, expected_bits, "normalized rows {}", case.name);
        }
        let actual = fit(
            prepared(case.prepared),
            case.options,
            case.batch.as_ref(),
            run(),
            &work,
        );
        match (actual, case.expected, case.error) {
            (Ok(actual), Some(mut expected), None) => {
                migrate_identity(&mut expected, &actual, &work);
                coordinates::compare(&actual, &mut expected, &case.name);
                assert_eq!(
                    serde_json::to_value(&actual).unwrap(),
                    serde_json::to_value(&expected).unwrap(),
                    "{}",
                    case.name
                );
                successful += 1;
            }
            (Err(actual), None, Some(expected)) => {
                match case.name.as_str() {
                    "density_more_than_fifty_groups" => {
                        assert!(matches!(actual, Failure::TooManyGroups));
                    }
                    "normalized_duplicates_too_many" => {
                        assert!(matches!(actual, Failure::GroupCount { maximum: 1 }));
                    }
                    "fixed_too_many_distinct" => {
                        assert!(matches!(actual, Failure::GroupCount { maximum: 3 }));
                    }
                    "missing_batch_before_empty" => {
                        assert!(matches!(actual, Failure::EmbeddingsRequired));
                    }
                    "empty_with_batch" => assert!(matches!(actual, Failure::Empty)),
                    _ => {}
                }
                assert_eq!(
                    code(&actual),
                    expected.code,
                    "{}: {} {actual:?}",
                    case.name,
                    expected.message
                );
            }
            (actual, _, _) => panic!("unexpected {}: {actual:?}", case.name),
        }
    }
    assert_eq!(successful, 13);
}

#[test]
fn native_clusters_work_and_unsupported_choices_fail_closed() {
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    for method in [ProjectionMethod::Umap, ProjectionMethod::Tsne] {
        let mut case = cases().remove(0);
        case.options.controls.projection = method;
        assert!(matches!(
            fit(
                prepared(case.prepared),
                case.options,
                case.batch.as_ref(),
                run(),
                &work
            ),
            Err(Failure::Unsupported)
        ));
    }
    let mut case = cases().remove(0);
    case.options.group_count = GroupCount::default();
    case.options.controls.cluster_algorithm = ClusterAlgorithm::Semantic;
    assert!(matches!(
        fit(
            prepared(case.prepared),
            case.options,
            case.batch.as_ref(),
            run(),
            &work
        ),
        Err(Failure::Unsupported)
    ));
    let case = cases().remove(0);
    work.max_bytes = 1024;
    assert_eq!(
        code(
            &fit(
                prepared(case.prepared),
                case.options,
                case.batch.as_ref(),
                run(),
                &work
            )
            .unwrap_err()
        ),
        "analysis_budget"
    );
    work.max_bytes = 512 * 1024 * 1024;
    signal.store(true, std::sync::atomic::Ordering::Relaxed);
    let case = cases().remove(0);
    assert_eq!(
        code(
            &fit(
                prepared(case.prepared),
                case.options,
                case.batch.as_ref(),
                run(),
                &work
            )
            .unwrap_err()
        ),
        "cancelled"
    );
    signal.store(false, std::sync::atomic::Ordering::Relaxed);
    work.deadline = Instant::now();
    let case = cases().remove(0);
    assert_eq!(
        code(
            &fit(
                prepared(case.prepared),
                case.options,
                case.batch.as_ref(),
                run(),
                &work
            )
            .unwrap_err()
        ),
        "analysis_timeout"
    );
}

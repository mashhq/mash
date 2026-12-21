use super::{load, load_accelerated_reranker, load_directml_embedding, load_reranker};
use crate::semantic::windows_runtime::catalog;
use std::path::PathBuf;

#[test]
#[ignore = "requires Windows ML catalog access, a compatible NVIDIA GPU and Mash test models"]
fn windows_ml_fastembed_preserves_directml_outputs() {
    let root = PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
    let (assets, _lease) = super::super::models::leased_assets(&root).unwrap();
    let texts = [
        "PostgreSQL uses a write-ahead log to recover transactions after a crash.",
        "The invoice is due at the end of the month.",
        "A short note.",
        "Add a covering index and compare the old and new query plans.",
    ];
    let query = "How does PostgreSQL recover after a crash?";

    // Load DirectML first to exercise registration after Mash has already
    // created its process-wide ONNX Runtime environment.
    let baseline_vectors = load_directml_embedding(&assets)
        .unwrap()
        .embed(texts, Some(4))
        .unwrap();
    let baseline_scores = load_reranker(&assets)
        .unwrap()
        .rerank(query, texts, false, Some(4))
        .unwrap();
    catalog::install().unwrap();
    let env = catalog::ready()
        .unwrap()
        .expect("Windows ML provider ready");
    assert!(
        env.devices()
            .any(|device| device.ep().ok() == Some("TensorRT-RTX"))
    );

    let (mut model, engine) = load(&assets).unwrap();
    assert_eq!(engine, "windows-ml");
    let vectors = model.embed(texts, Some(4)).unwrap();
    assert_eq!(vectors.len(), texts.len());
    for (expected, actual) in baseline_vectors.iter().zip(vectors) {
        assert_eq!(actual.len(), 384);
        assert!(actual.iter().all(|value| value.is_finite()));
        // The vectors are normalized by the same FastEmbed pooling code.
        let cosine = expected.iter().zip(actual).map(|(a, b)| a * b).sum::<f32>();
        assert!(cosine > 0.999, "embedding cosine {cosine}");
    }

    let (mut ranker, engine) = load_accelerated_reranker(&assets).unwrap();
    assert_eq!(engine, "windows-ml");
    let reranked = ranker.rerank(query, texts, false, Some(4)).unwrap();
    assert_eq!(reranked.len(), texts.len());
    for (expected, actual) in baseline_scores.iter().zip(reranked) {
        assert_eq!(expected.index, actual.index);
        assert!((expected.score - actual.score).abs() < 0.05);
    }
}

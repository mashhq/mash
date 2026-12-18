//! Old Python results are decoded, never renamed to a new fitting recipe.
use super::{ReportResult, Saved};
use serde_json::Value;

#[test]
fn analytics_legacy_python_topic_reports_preserve_identity_and_applied_labels() {
    for (algorithm, raw) in [
        (
            "nmf",
            include_str!("../../../insights/tests/fixtures/legacy_python_nmf_report.json"),
        ),
        (
            "lda",
            include_str!("../../../insights/tests/fixtures/legacy_python_lda_report.json"),
        ),
    ] {
        let original: Value = serde_json::from_str(raw).unwrap();
        let saved: Saved = serde_json::from_str(raw).unwrap();
        assert!(matches!(saved.result, Some(ReportResult::Analysis(_))));
        let encoded = serde_json::to_value(saved).unwrap();
        let before = &original["result"];
        let after = &encoded["result"];
        for field in [
            "run_id",
            "topics",
            "units",
            "topic_weights",
            "coverage",
            "score_kind",
            "preparation_changes",
        ] {
            assert_eq!(after[field], before[field], "{algorithm}: {field}");
        }
        for field in [
            "run_id",
            "algorithm",
            "recipe",
            "software",
            "input_fingerprint",
            "source_revision",
            "executed_at",
            "presentation",
        ] {
            assert_eq!(after["provenance"][field], before["provenance"][field]);
        }
        assert!(
            after["provenance"]["algorithm"]
                .as_str()
                .unwrap()
                .contains(algorithm)
        );
        let labels = &encoded["definition"]["analysis_presentation"]["labels"];
        assert_eq!(
            labels,
            &original["definition"]["analysis_presentation"]["labels"]
        );
        assert_eq!(labels[0]["signature"], after["topics"][0]["signature"]);
        assert_eq!(labels[0]["label"], "My orchard work");
        assert_eq!(after["topics"][0]["label_method"], "keywords");
        for name in ["summary", "timeline", "wordcloud:topic-1"] {
            for field in ["columns", "rows"] {
                assert_eq!(after["charts"][name][field], before["charts"][name][field]);
            }
            // Existing Rust chart serialization omits absent optional fields;
            // Python emitted those as null. Compare the actual shared hint.
            let hint: super::Chart =
                serde_json::from_value(before["charts"][name]["visualization"].clone()).unwrap();
            hint.validate().unwrap();
            assert_eq!(
                after["charts"][name]["visualization"],
                serde_json::to_value(hint).unwrap()
            );
        }
        assert_eq!(after["charts"]["summary"]["rows"][0][1], "My orchard work");
        let roundtrip: Saved = serde_json::from_value(encoded.clone()).unwrap();
        assert_eq!(serde_json::to_value(roundtrip).unwrap(), encoded);
    }
}

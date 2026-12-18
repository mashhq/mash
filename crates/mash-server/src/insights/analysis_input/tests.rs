use super::*;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

fn decoded(value: &serde_json::Value) -> Result<Option<Input>, Vec<u8>> {
    let cancelled = AtomicBool::new(false);
    decode(
        &serde_json::to_vec(value).unwrap(),
        &super::super::analysis::topics::Work {
            deadline: Instant::now() + Duration::from_secs(2),
            cancelled: &cancelled,
            max_bytes: 4096,
        },
    )
}

fn error(value: &serde_json::Value) -> serde_json::Value {
    let Err(error) = decoded(value) else {
        panic!("expected malformed request")
    };
    serde_json::from_slice(&error).unwrap()
}

#[test]
fn insights_prepare_ingress_preserves_defaults_explicit_empty_and_original_dates() {
    let request = serde_json::json!({"operation":"analysis","nodes":[],"request":{
        "action":"prepare","controls":{"focus":{"description":"task"}},
        "selection":{"agents":[],"start":"19700101T000000.000001Z","end":"19700101T000000.000999Z"}
    }});
    let input = decoded(&request).ok().flatten().unwrap();
    assert_eq!(input.nodes, Some(Vec::new()));
    assert_eq!(input.options.selection.agents, Some(Vec::new()));
    assert_eq!(
        input.options.selection.start.as_deref(),
        Some("19700101T000000.000001Z")
    );
    assert_eq!(input.options.limits.timeout_ms, 120_000);
    assert_eq!(input.options.controls.focus.unwrap().min_similarity, 0.35);
    assert!(input.claim.is_none());
}

#[test]
fn insights_prepare_ingress_refuses_ambiguous_malformed_and_unknown_selection() {
    for (field, value) in [
        ("selection", serde_json::json!([])),
        ("limits", serde_json::json!([1, 2, 3, 4])),
        ("embeddings", serde_json::json!({"recipe":"unknown"})),
        ("controls", serde_json::json!({"topic_algorithm":"unknown"})),
    ] {
        let mut body = serde_json::json!({"operation":"analysis","request":{"action":"prepare"}});
        body["request"][field] = value;
        assert_eq!(error(&body)["error"]["code"], "invalid_request");
    }
    let unknown = serde_json::json!({"operation":"analysis","request":{"action":"prepare","selection":{"agents":["new-agent"]}}});
    assert_eq!(error(&unknown)["error"]["code"], "unknown_selection");
    let ambiguous = serde_json::json!({"operation":"analysis","dataset":{"sources":[],"source_revision":"r"},"nodes":null,"request":{"action":"prepare"}});
    assert_eq!(error(&ambiguous)["error"]["code"], "invalid_request");
    let invalid_embedding = serde_json::json!({"operation":"analysis","request":{"action":"prepare"},"embedding_batch":{"vectors":[[]],"dimensions":1,"recipe":"r","device":"cpu","model":"m"}});
    assert_eq!(
        error(&invalid_embedding)["error"]["code"],
        "invalid_request"
    );
}

#[test]
fn insights_prepare_dataset_defaults_are_actual_shared_records_not_positional_arrays() {
    let body = serde_json::json!({"operation":"analysis","dataset":{"sources":[],"source_revision":"r"},"request":{"action":"prepare"}});
    assert!(decoded(&body).ok().flatten().unwrap().claim.is_some());
    for field in [
        "chats",
        "messages",
        "turns",
        "evidence",
        "memories",
        "tool_calls",
        "sources",
    ] {
        let mut invalid = body.clone();
        invalid["dataset"][field] = serde_json::json!([[]]);
        assert_eq!(
            error(&invalid)["error"]["code"],
            "invalid_request",
            "{field}"
        );
    }
}

#[test]
fn insights_topics_ingress_keeps_unported_semantic_operations_on_the_runtime() {
    for algorithm in ["nmf", "lda"] {
        let body = serde_json::json!({"operation":"analysis","request":{
            "action":"topics","topic_count":2,"controls":{"topic_algorithm":algorithm}
        }});
        assert!(
            decoded(&body)
                .unwrap_or_else(|_| panic!("lexical request"))
                .is_some()
        );
    }
    for controls in [
        serde_json::json!({"topic_algorithm":"bertopic"}),
        serde_json::json!({"topic_algorithm":"bertopic","focus":{"description":"orchard"}}),
    ] {
        let body = serde_json::json!({"operation":"analysis","request":{
            "action":"topics","controls":controls
        }});
        assert!(
            decoded(&body)
                .unwrap_or_else(|_| panic!("existing semantic request"))
                .is_none()
        );
    }
    let batch = serde_json::json!({"operation":"analysis","request":{"action":"topics"},
        "embedding_batch":{"vectors":[],"dimensions":1,"recipe":"r","device":"cpu","model":"m"}});
    assert!(
        decoded(&batch)
            .unwrap_or_else(|_| panic!("existing batch metadata"))
            .is_none()
    );
}

#[test]
fn insights_focused_lexical_ingress_owns_missing_and_actual_batch_requests() {
    for algorithm in ["nmf", "lda"] {
        let mut body = serde_json::json!({"operation":"analysis","request":{
            "action":"topics","topic_count":1,
            "controls":{"topic_algorithm":algorithm,"focus":{"description":"orchard"}}
        }});
        let input = decoded(&body)
            .unwrap_or_else(|_| panic!("focused lexical ingress"))
            .unwrap();
        assert!(input.options.controls.focus.is_some());
        assert!(input.embedding.is_none());
        body["embedding_batch"] = serde_json::json!({"vectors":[{"fingerprint":"unit","values":[1.0]}],
            "dimensions":1,"recipe":"real-recipe","device":"cpu","model":"real-model"});
        let input = decoded(&body)
            .unwrap_or_else(|_| panic!("focused batch ingress"))
            .unwrap();
        assert_eq!(input.embedding.unwrap().recipe, "real-recipe");
        body["embedding_batch"]["vectors"] = serde_json::json!([["unit", [1.0]]]);
        assert_eq!(error(&body)["error"]["code"], "invalid_request");
    }
}

#[test]
fn insights_categories_ingress_uses_real_batch_with_category_precedence() {
    for algorithm in ["nmf", "lda", "bertopic"] {
        let body = serde_json::json!({"operation":"analysis","request":{
            "action":"topics","topic_count":"auto","controls":{"topic_algorithm":algorithm,
                "categories":[{"id":"fruit","name":"Fruit","description":"orchard"}]}
        },"embedding_batch":{"vectors":[{"fingerprint":"unit","values":[-0.5,1.0]}],
            "dimensions":2,"recipe":"real-recipe","device":"cpu","model":"real-model"}});
        let input = decoded(&body)
            .unwrap_or_else(|_| panic!("category request"))
            .unwrap();
        let batch = input.embedding.unwrap();
        assert_eq!(batch.recipe, "real-recipe");
        assert_eq!(batch.model, "real-model");
        assert_eq!(batch.device, "cpu");
        assert_eq!(batch.dimensions, 2);
        assert_eq!(batch.vectors[0].fingerprint, "unit");
        assert_eq!(batch.vectors[0].values, [-0.5, 1.0]);
    }
}

#[test]
fn insights_categories_ingress_refuses_positional_duplicate_and_unknown_batch_fields() {
    let prefix = r#"{"operation":"analysis","request":{"action":"topics","controls":{"categories":[{"id":"fruit","name":"Fruit","description":"orchard"}]}},"embedding_batch":"#;
    let batch = r#"{"vectors":[{"fingerprint":"unit","values":[1.0]}],"dimensions":1,"recipe":"r","device":"cpu","model":"m"}"#;
    for invalid in [
        r#"[[],"r","cpu","m",1]"#.to_owned(),
        batch.replace(
            r#"{"fingerprint":"unit","values":[1.0]}"#,
            r#"["unit",[1.0]]"#,
        ),
        batch.replace(r#""dimensions":1"#, r#""dimensions":1,"dimensions":1"#),
        batch.replace(
            r#""fingerprint":"unit""#,
            r#""fingerprint":"unit","fingerprint":"unit""#,
        ),
        batch.replace(r#""model":"m""#, r#""model":"m","extra":true"#),
        batch.replace(r#""values":[1.0]"#, r#""values":[1.0],"extra":true"#),
        batch.replace(r#""values":[1.0]"#, r#""values":[1e400]"#),
        batch.replace(r#""dimensions":1"#, r#""dimensions":0"#),
    ] {
        let cancelled = AtomicBool::new(false);
        let error = decode(
            format!("{prefix}{invalid}}}").as_bytes(),
            &super::super::analysis::topics::Work {
                deadline: Instant::now() + Duration::from_secs(2),
                cancelled: &cancelled,
                max_bytes: 4096,
            },
        )
        .err()
        .unwrap();
        let error: serde_json::Value = serde_json::from_slice(&error).unwrap();
        assert_eq!(error["error"]["code"], "invalid_request", "{invalid}");
    }
}

use super::*;
use axum::extract::FromRequestParts;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

fn result() -> AnalysisResult {
    let cases: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../topics_result/categories/goldens.json"
    ))
    .unwrap();
    serde_json::from_value(
        cases["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find_map(|case| case.get("expected").filter(|value| !value.is_null()))
            .unwrap()
            .clone(),
    )
    .unwrap()
}

#[test]
fn insights_category_report_completion_preserves_labels_revision_and_definition_only_storage() {
    let signal = AtomicBool::new(false);
    let work = topics::Work {
        cancelled: &signal,
        deadline: Instant::now() + Duration::from_secs(30),
        max_bytes: 64 * 1024 * 1024,
    };
    let root = tempfile::tempdir().unwrap();
    let result = result();
    let AnalysisResult::Topics {
        provenance, topics, ..
    } = &result
    else {
        panic!("topics")
    };
    let definition=serde_json::from_value(serde_json::json!({"name":"Categories","analysis":provenance.request,"analysis_presentation":{"labels":[{"signature":topics[0].signature,"label":"My category label"}]}})).unwrap();
    let store = reports::Store::open(root.path(), &work).unwrap();
    let original = store.save(&definition, None, None, &work).unwrap();
    let path = root.path().join(format!("{}.json", original.id));
    let before = std::fs::read(&path).unwrap();
    let bytes = finish(
        root.path(),
        &original,
        Box::new(result.clone()),
        &work,
        Code::AnalysisTimeout,
    )
    .unwrap();
    let response: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(response["ok"], true);
    assert_eq!(response["result"]["reports"][0]["needs_refresh"], false);
    assert_eq!(
        response["result"]["reports"][0]["definition"]["analysis_presentation"]["labels"][0]["label"],
        "My category label"
    );
    assert_eq!(
        response["result"]["reports"][0]["result"],
        serde_json::to_value(&result).unwrap()
    );
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "refresh never stores fitted rows"
    );
    store
        .save(
            &definition,
            Some(&original.id),
            Some(original.revision),
            &work,
        )
        .unwrap();
    assert!(matches!(
        finish(
            root.path(),
            &original,
            Box::new(result),
            &work,
            Code::AnalysisTimeout
        ),
        Err(reports::Error::Conflict)
    ));
}

#[test]
fn insights_category_result_retained_counter_charges_spare_capacity_and_cancel() {
    let signal = AtomicBool::new(false);
    let work = topics::Work {
        cancelled: &signal,
        deadline: Instant::now() + Duration::from_secs(30),
        max_bytes: 64 * 1024 * 1024,
    };
    let mut result = result();
    let original = category::retained::bytes(&result, &work).unwrap();
    let AnalysisResult::Topics { units, .. } = &mut result else {
        panic!("topics")
    };
    units.reserve_exact(1000);
    let larger = category::retained::bytes(&result, &work).unwrap();
    assert!(larger >= original + 1000 * size_of::<mash_protocol::insights::analysis::Member>());
    assert!(matches!(
        category::retained::bytes(
            &result,
            &topics::Work {
                max_bytes: larger - 1,
                ..work
            }
        ),
        Err(topics::Error::Budget)
    ));
    signal.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(matches!(
        category::retained::bytes(&result, &work),
        Err(topics::Error::Cancelled)
    ));
}

#[tokio::test]
async fn insights_category_report_cannot_use_untrusted_upload_without_canonical_authority() {
    let signal = AtomicBool::new(false);
    let work = topics::Work {
        cancelled: &signal,
        deadline: Instant::now() + Duration::from_secs(30),
        max_bytes: 64 * 1024 * 1024,
    };
    let result = result();
    let AnalysisResult::Topics { provenance, .. } = result else {
        panic!("topics")
    };
    let root = tempfile::tempdir().unwrap();
    let definition = serde_json::from_value(
        serde_json::json!({"name":"Categories","analysis":provenance.request}),
    )
    .unwrap();
    let store = reports::Store::open(root.path(), &work).unwrap();
    let saved = store.save(&definition, None, None, &work).unwrap();
    let before = std::fs::read(root.path().join(format!("{}.json", saved.id))).unwrap();
    let dataset=serde_json::from_value(serde_json::json!({"format_version":1,"source_revision":"uploaded","sources":[{"id":"s","node":"forbidden-machine","revision":1,"record_revision":"r","schema_version":1,"coverage":"complete"}],"chats":[],"messages":[],"turns":[],"memories":[],"evidence":[]})).unwrap();
    let claim = crate::insights::source::Claim::new(dataset, &work).unwrap();
    let app = crate::insights::http_tests::app(None);
    let identity = crate::Identity {
        group_id: "chart-fixture".into(),
        node_id: "machine".into(),
        generation: "fixture".into(),
        dimensions: 384,
    };
    let (mut parts, ()) = axum::http::Request::new(()).into_parts();
    let asking = crate::usage::Asking::from_request_parts(&mut parts, &())
        .await
        .unwrap();
    let capacity = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    let request = super::super::Request {
        app: &app,
        identity: &identity,
        client: None,
        asking,
        directory: root.path().to_path_buf(),
        deadline: work.deadline,
        cancelled: std::sync::Arc::new(AtomicBool::new(false)),
    };
    let refresh = service::AnalysisRefresh {
        report: saved,
        options: provenance.request,
        claim,
        embedding_batch: None,
    };
    let bytes = request
        .run(
            Box::new(refresh),
            capacity.clone().acquire_owned().await.unwrap(),
        )
        .await
        .unwrap_or_else(|_| panic!("authority error must use analytical envelope"))
        .unwrap();
    let answer: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(answer["error"]["code"], "unknown_selection");
    assert_eq!(capacity.available_permits(), 1);
    assert_eq!(
        std::fs::read(
            std::fs::read_dir(root.path())
                .unwrap()
                .find_map(|entry| {
                    let path = entry.unwrap().path();
                    (path
                        .extension()
                        .is_some_and(|extension| extension == "json"))
                    .then_some(path)
                })
                .unwrap()
        )
        .unwrap(),
        before
    );
}

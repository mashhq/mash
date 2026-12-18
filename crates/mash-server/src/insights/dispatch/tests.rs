use super::*;

fn decoded(body: Bytes) -> Answer {
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    decode(
        body,
        &crate::insights::analysis::topics::Work {
            deadline: std::time::Instant::now() + Duration::from_secs(2),
            cancelled: &cancelled,
            max_bytes: 4096,
        },
    )
}

#[tokio::test]
async fn insights_blocking_work_keeps_capacity_after_deadline_and_cancellation() {
    for cancel in [false, true] {
        let capacity = crate::insights::capacity();
        let first = capacity.clone().acquire_owned().await.unwrap();
        let second = capacity.clone().acquire_owned().await.unwrap();
        let (entered, started) = tokio::sync::oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let (finished, done) = tokio::sync::oneshot::channel();
        let request = tokio::spawn(work(first, if cancel { 30_000 } else { 1 }, move || {
            let _ = entered.send(());
            wait.recv().unwrap();
            let _ = finished.send(());
            Answer::Complete(Vec::new())
        }));
        started.await.unwrap();
        if cancel {
            request.abort();
        }
        if cancel {
            assert!(request.await.is_err_and(|error| error.is_cancelled()));
        } else {
            let (Answer::Complete(bytes), permit) = request.await.unwrap().ok().unwrap() else {
                panic!("deadline envelope")
            };
            assert!(permit.is_none());
            let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(value["error"]["code"], "deadline");
        }
        assert!(capacity.clone().try_acquire_owned().is_err());
        release.send(()).unwrap();
        done.await.unwrap();
        let recovered = tokio::time::timeout(Duration::from_secs(2), capacity.acquire())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(capacity.available_permits(), 0);
        drop(recovered);
        drop(second);
        assert_eq!(capacity.available_permits(), 2);
    }
}

#[test]
fn insights_discriminator_preserves_other_operations_bytes_and_refuses_malformed() {
    let raw = br#" { "operation" : "analysis", "opaque": [1, {"name":"value"}] } "#;
    let Answer::Forward(bytes) = decoded(Bytes::from_static(raw)) else {
        panic!("forwarded")
    };
    assert_eq!(&bytes[..], raw);
    let escaped = br#"{"operation":"anal\u0079sis","opaque":1}"#;
    let Answer::Forward(bytes) = decoded(Bytes::from_static(escaped)) else {
        panic!("escaped operation is still forwarded")
    };
    assert_eq!(&bytes[..], escaped);
    for raw in [
        "{",
        "{}",
        "null",
        r#"{"operation":17}"#,
        r#"{"operation":"chart","operation":"other"}"#,
    ] {
        let Answer::Complete(bytes) = decoded(Bytes::copy_from_slice(raw.as_bytes())) else {
            panic!("refused")
        };
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["error"]["code"], "invalid_request");
    }
}

#[test]
fn insights_discriminator_bounds_escaped_tags_before_allocating_decoded_names() {
    // Escaping cannot bypass the native reflection validator. This tag is
    // valid, but its old opaque payload is not a reflection request.
    let escaped = br#"{"operation":"reflec\u0074ion_prompts","opaque":1}"#;
    let Answer::Complete(bytes) = decoded(Bytes::from_static(escaped)) else {
        panic!("native reflection validates the body after unescaping its tag");
    };
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value["error"]["code"], "invalid_request");
    let escaped = br#"{"operation":"analysis","request":{"action":"clu\u0073ters"},"opaque":1}"#;
    let Answer::Complete(bytes) = decoded(Bytes::from_static(escaped)) else {
        panic!("retired cluster fitting validates and refuses its envelope")
    };
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value["error"]["code"], "invalid_request");
    let escaped = br#"{"operation":"analysis","request":{"action":"top\u0069cs"}}"#;
    let Answer::Complete(bytes) = decoded(Bytes::from_static(escaped)) else {
        panic!("escaped retired topics are refused before execution")
    };
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value["error"]["code"], "invalid_options");
    let escaped = br#"{"operation":"analysis","request":{"action":"prepa\u0072e"}}"#;
    let Answer::Prepare(input) = decoded(Bytes::from_static(escaped)) else {
        panic!("escaped prepare reaches canonical execution")
    };
    assert_eq!(
        input.options.action,
        mash_protocol::insights::analysis::Action::Prepare
    );
    let unknown = br#"{"operation":"analysis","request":{"action":"top\u0069cs"},"opaque":1}"#;
    let Answer::Complete(bytes) = decoded(Bytes::from_static(unknown)) else {
        panic!("canonical execution refuses unknown fields")
    };
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value["error"]["code"], "invalid_request");
    for field in ["operation", "action"] {
        let huge = "\\u0061".repeat(1024);
        let body = if field == "operation" {
            format!(r#"{{"operation":"{huge}"}}"#)
        } else {
            format!(r#"{{"operation":"analysis","request":{{"action":"{huge}"}}}}"#)
        };
        let Answer::Complete(bytes) = decoded(Bytes::from(body)) else {
            panic!("bounded invalid tag");
        };
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["error"]["code"], "invalid_request");
    }
}

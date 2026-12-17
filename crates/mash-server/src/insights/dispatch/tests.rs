use super::*;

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
    let Answer::Forward(bytes) = decode(Bytes::from_static(raw)) else {
        panic!("forwarded")
    };
    assert_eq!(&bytes[..], raw);
    let escaped = br#"{"operation":"anal\u0079sis","opaque":1}"#;
    let Answer::Forward(bytes) = decode(Bytes::from_static(escaped)) else {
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
        let Answer::Complete(bytes) = decode(Bytes::copy_from_slice(raw.as_bytes())) else {
            panic!("refused")
        };
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["error"]["code"], "invalid_request");
    }
}

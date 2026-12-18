use super::*;

fn budget(error: &Error) {
    assert!(
        matches!(error, Error::Store(StoreError::Work(topics::Error::Budget))),
        "{error:?}"
    );
}

#[test]
fn document_service_admits_owned_request_before_opening_store_and_preserves_old_files() {
    let signal = AtomicBool::new(false);
    let full = work(&signal);
    let temp = tempfile::tempdir().unwrap();
    let created = call(
        Action::Save {
            definition: Box::new(definition()),
            id: None,
            expected_revision: None,
        },
        temp.path(),
        &full,
    )
    .reports
    .remove(0);
    let path = temp
        .path()
        .join("documents")
        .join(format!("{}.json", created.id));
    let before = std::fs::read(&path).unwrap();
    let smaller = Work {
        max_bytes: 256 * 1024,
        ..full
    };
    assert_eq!(
        call(
            Action::Get {
                id: created.id.clone()
            },
            temp.path(),
            &smaller
        )
        .reports
        .len(),
        1
    );
    let mut id = String::with_capacity(240 * 1024);
    id.push_str(&created.id);
    let owned = request(Action::Get { id }, false);
    assert!(request_bytes(&owned, &full).unwrap() >= 240 * 1024);
    budget(&execute(owned, temp.path(), now(), &smaller).err().unwrap());
    assert_eq!(std::fs::read(path).unwrap(), before);
    let missing = temp.path().join("not-opened");
    let mut id = String::with_capacity(8192);
    id.push_str(&"a".repeat(32));
    budget(
        &execute(
            request(Action::Get { id }, false),
            &missing,
            now(),
            &Work {
                max_bytes: 4096,
                ..full
            },
        )
        .err()
        .unwrap(),
    );
    assert!(!missing.exists());
}

#[test]
fn document_service_response_spare_capacities_and_complete_encoding_are_admitted() {
    let signal = AtomicBool::new(false);
    let full = work(&signal);
    let response = Documents {
        reports: Vec::with_capacity(32),
        prepared: None,
    };
    let held = response_bytes(&response, &full).unwrap();
    assert!(held >= 32 * size_of::<SavedDocument>());
    budget(
        &response_bytes(
            &response,
            &Work {
                max_bytes: held - 1,
                ..full
            },
        )
        .err()
        .unwrap(),
    );
    let temp = tempfile::tempdir().unwrap();
    let response = call(
        Action::Save {
            definition: Box::new(definition()),
            id: None,
            expected_revision: None,
        },
        temp.path(),
        &full,
    );
    let raw = encode(&response, &full).unwrap();
    let held = response_bytes(&response, &full).unwrap();
    let exact = Work {
        max_bytes: held + raw.len(),
        ..full
    };
    assert_eq!(encode(&response, &exact).unwrap(), raw);
    budget(
        &encode(
            &response,
            &Work {
                max_bytes: exact.max_bytes - 1,
                ..full
            },
        )
        .err()
        .unwrap(),
    );
    let mut prepared = call(
        Action::Month {
            preset: mash_protocol::insights::documents::MonthPreset {
                month: "2026-11-01".into(),
                time_zone: "UTC".into(),
            },
        },
        temp.path(),
        &full,
    );
    let previous = response_bytes(&prepared, &full).unwrap();
    prepared.prepared.as_mut().unwrap().scope_key.reserve(8192);
    let next = response_bytes(&prepared, &full).unwrap();
    assert!(next >= previous + 8192);
}

#[test]
fn document_service_decode_and_execution_preserve_typed_interruptions_and_expansion_limits() {
    let signal = AtomicBool::new(false);
    let full = work(&signal);
    let body = br#"{"operation":"document","request":{"action":"save","definition":{"name":"Review","time_zone":"UTC"}}}"#;
    budget(
        &decode(
            body,
            &Work {
                max_bytes: body.len() - 1,
                ..full
            },
        )
        .err()
        .unwrap(),
    );
    budget(
        &decode(
            body,
            &Work {
                max_bytes: body.len() * 2,
                ..full
            },
        )
        .err()
        .unwrap(),
    );
    let cancelled = AtomicBool::new(true);
    for work in [
        Work {
            cancelled: &cancelled,
            ..full
        },
        Work {
            deadline: Instant::now(),
            ..full
        },
    ] {
        assert!(matches!(
            decode(body, &work),
            Err(Error::Store(StoreError::Work(
                topics::Error::Cancelled | topics::Error::Deadline
            )))
        ));
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("not-opened");
        assert!(matches!(
            execute(request(Action::List, false), &root, now(), &work),
            Err(Error::Store(StoreError::Work(
                topics::Error::Cancelled | topics::Error::Deadline
            )))
        ));
        assert!(!root.exists());
    }
}

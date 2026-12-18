use super::*;

fn unchanged(store: &Store, path: &Path, raw: &str) {
    assert_eq!(std::fs::read_to_string(path).unwrap(), raw);
    assert_eq!(
        std::fs::read_dir(&store.directory)
            .unwrap()
            .filter(|entry| entry
                .as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|ext| ext == "json"))
            .count(),
        1
    );
}

#[test]
fn document_service_every_returned_record_requires_capability_before_duplicate_writes() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path(), &work).unwrap();
    let references: serde_json::Value =
        serde_json::from_str(include_str!("../../oracles.json")).unwrap();
    let old: SavedDocument =
        serde_json::from_value(references["lifecycle"]["updated"].clone()).unwrap();
    let path = store.directory.join(format!("{}.json", old.id));
    let raw = references["lifecycle"]["updated_disk"].as_str().unwrap();
    std::fs::write(&path, raw).unwrap();
    for action in [
        Action::List,
        Action::Get { id: old.id.clone() },
        Action::Prepare {
            id: old.id.clone(),
            expected_revision: old.revision,
        },
        Action::Duplicate {
            id: old.id.clone(),
            expected_revision: old.revision,
            name: " ".into(),
        },
        Action::Save {
            definition: Box::new(definition()),
            id: Some(old.id.clone()),
            expected_revision: Some(old.revision),
        },
    ] {
        assert!(matches!(
            execute(request(action, false), temp.path(), now(), &work),
            Err(Error::UpgradeRequired)
        ));
        unchanged(&store, &path, raw);
    }
    assert!(matches!(
        execute(
            request(
                Action::Duplicate {
                    id: old.id.clone(),
                    expected_revision: 1,
                    name: " ".into()
                },
                false
            ),
            temp.path(),
            now(),
            &work
        ),
        Err(Error::Store(StoreError::Conflict))
    ));
    assert!(matches!(
        execute(
            request(
                Action::Duplicate {
                    id: old.id.clone(),
                    expected_revision: old.revision,
                    name: " ".into()
                },
                true
            ),
            temp.path(),
            now(),
            &work
        ),
        Err(Error::Store(StoreError::InvalidDefinition(_)))
    ));
    let prepared = call(
        Action::Prepare {
            id: old.id.clone(),
            expected_revision: old.revision,
        },
        temp.path(),
        &work,
    );
    assert!(prepared.prepared.is_some());
    // Released delete returns no record and does not require the capability.
    let response = execute(
        request(
            Action::Delete {
                id: old.id,
                expected_revision: old.revision,
            },
            false,
        ),
        temp.path(),
        now(),
        &work,
    )
    .unwrap();
    assert!(response.reports.is_empty());
    assert!(!path.exists());
}

#[test]
fn document_service_prepare_resolves_calendar_before_returned_capability_check() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path(), &work).unwrap();
    let references: serde_json::Value =
        serde_json::from_str(include_str!("../../oracles.json")).unwrap();
    let mut old: SavedDocument =
        serde_json::from_value(references["lifecycle"]["updated"].clone()).unwrap();
    old.definition.period = mash_protocol::insights::documents::DateRange::Month {
        month: None,
        offset: -1200,
    };
    let path = store.directory.join(format!("{}.json", old.id));
    std::fs::write(path, serde_json::to_vec(&old).unwrap()).unwrap();
    let error = execute(
        request(
            Action::Prepare {
                id: old.id,
                expected_revision: old.revision,
            },
            false,
        ),
        temp.path(),
        "0001-01-15T12:00:00Z".parse().unwrap(),
        &work,
    )
    .err()
    .unwrap();
    assert!(!matches!(error, Error::UpgradeRequired));
    assert!(matches!(
        error,
        Error::Store(StoreError::InvalidDefinition(_)) | Error::Period(_)
    ));
}

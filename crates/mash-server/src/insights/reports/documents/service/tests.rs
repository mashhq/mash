use super::*;
use crate::insights::reports::{Error as StoreError, documents::Error};
use mash_protocol::insights::documents::{Definition, SavedDocument};
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

mod boundary;
mod input;
mod lifecycle;

fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: 256 * 1024 * 1024,
    }
}
fn now() -> jiff::Timestamp {
    "2026-12-18T12:00:00Z".parse().unwrap()
}
fn request(action: Action, accepted: bool) -> Request {
    Request {
        request: action,
        question_periods: accepted,
    }
}
fn definition() -> Definition {
    serde_json::from_str(r#"{"name":"Review","time_zone":"UTC"}"#).unwrap()
}
fn call(action: Action, root: &Path, work: &Work<'_>) -> Documents {
    execute(request(action, true), root, now(), work).unwrap()
}

#[test]
fn document_service_month_matches_genuine_presets_without_opening_a_store() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let references: serde_json::Value =
        serde_json::from_str(include_str!("../oracles.json")).unwrap();
    let temp = tempfile::tempdir().unwrap();
    // A regular file cannot hold a documents directory; Month still succeeds.
    let root = temp.path().join("configured-root");
    std::fs::write(&root, b"untouched").unwrap();
    for expected in references["presets"].as_array().unwrap() {
        let preset = serde_json::from_value(expected["preset"].clone()).unwrap();
        let actual = call(Action::Month { preset }, &root, &work);
        let expected =
            serde_json::from_value::<mash_protocol::insights::documents::PreparedDocument>(
                expected.clone(),
            )
            .unwrap();
        assert_eq!(
            serde_json::to_value(actual.prepared.unwrap()).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }
    assert_eq!(std::fs::read(root).unwrap(), b"untouched");
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
}

#[test]
fn document_service_real_store_dispatches_every_definition_operation() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let created = call(
        Action::Save {
            definition: Box::new(definition()),
            id: None,
            expected_revision: None,
        },
        root,
        &work,
    )
    .reports
    .remove(0);
    assert_eq!(created.revision, 1);
    let id = created.id.clone();
    let path = root.join("documents").join(format!("{id}.json"));
    let original = std::fs::read(&path).unwrap();
    assert_eq!(call(Action::List, root, &work).reports.len(), 1);
    let found = call(Action::Get { id: id.clone() }, root, &work);
    assert_eq!(
        serde_json::to_value(&found.reports[0]).unwrap(),
        serde_json::to_value(&created).unwrap()
    );
    let prepared = call(
        Action::Prepare {
            id: id.clone(),
            expected_revision: 1,
        },
        root,
        &work,
    )
    .prepared
    .unwrap();
    assert_eq!(prepared.period.start, "2026-11-01T00:00:00+00:00");
    assert_eq!(prepared.period.end, "2026-12-01T00:00:00+00:00");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let copy = call(
        Action::Duplicate {
            id: id.clone(),
            expected_revision: 1,
            name: "Copy".into(),
        },
        root,
        &work,
    )
    .reports
    .remove(0);
    assert_ne!(copy.id, id);
    assert_eq!(copy.definition.name, "Copy");
    assert_eq!(call(Action::List, root, &work).reports.len(), 2);
    let updated = call(
        Action::Save {
            definition: Box::new(copy.definition),
            id: Some(id.clone()),
            expected_revision: Some(1),
        },
        root,
        &work,
    )
    .reports
    .remove(0);
    assert_eq!(updated.revision, 2);
    assert!(matches!(
        execute(
            request(
                Action::Prepare {
                    id: id.clone(),
                    expected_revision: 1
                },
                true
            ),
            root,
            now(),
            &work
        ),
        Err(Error::Store(StoreError::Conflict))
    ));
    let deleted = call(
        Action::Delete {
            id: copy.id,
            expected_revision: 1,
        },
        root,
        &work,
    );
    assert!(deleted.reports.is_empty() && deleted.prepared.is_none());
    assert_eq!(call(Action::List, root, &work).reports.len(), 1);
    let raw = encode(&found, &work).unwrap();
    let decoded: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(decoded["ok"], true);
    assert_eq!(decoded["result"], serde_json::to_value(found).unwrap());
}

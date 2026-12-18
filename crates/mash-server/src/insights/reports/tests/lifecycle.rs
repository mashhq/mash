//! Independently executed public Python lifecycle and request-shape references.
use super::*;
use mash_protocol::insights::reports::ReportResult;
use serde::Deserialize;

#[derive(Deserialize)]
struct References {
    actions: Vec<Case>,
    initial_disk: String,
    after_complete_disk: String,
    complete: Saved,
    result: ReportResult,
    updated: Saved,
    duplicate: Saved,
    steps: Vec<Step>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    input: serde_json::Value,
    accepted: bool,
}
#[derive(Deserialize)]
struct Step {
    name: String,
    code: String,
}
fn references() -> References {
    serde_json::from_str(include_str!("../lifecycle.json")).unwrap()
}

#[test]
fn saved_report_actions_match_unchanged_python_request_boundaries() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    for case in references().actions {
        let native = serde_json::from_value::<Action>(case.input)
            .map_err(|_| ())
            .and_then(|action| validate(&action, &work).map_err(|_| ()));
        assert_eq!(native.is_ok(), case.accepted, "{}", case.name);
    }
}

#[test]
fn complete_refresh_composition_matches_actual_python_and_never_materializes_rows() {
    let reference = references();
    let temp = tempfile::tempdir().unwrap();
    let initial: Saved = serde_json::from_str(&reference.initial_disk).unwrap();
    let path = temp.path().join(format!("{}.json", initial.id));
    std::fs::write(&path, &reference.initial_disk).unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let store = Store::open(temp.path(), &work).unwrap();
    let reopened = store.get(&initial.id, &work).unwrap();
    assert_eq!(
        serde_json::to_value(reopened).unwrap(),
        serde_json::to_value(&initial).unwrap()
    );
    // The test caller retains its owned result through the check, then moves
    // it into the envelope. Store Work represents the remaining allocation.
    let mut complete = store.refreshed_definition(&initial.id, 1, &work).unwrap();
    complete.result = Some(reference.result);
    assert_eq!(
        serde_json::to_value(complete).unwrap(),
        serde_json::to_value(reference.complete).unwrap()
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        reference.after_complete_disk
    );
    assert_eq!(reference.after_complete_disk, reference.initial_disk);

    let mut next_definition = definition("Updated");
    next_definition.sql = Some("SELECT 2".to_owned());
    let updated = store
        .save(&next_definition, Some(&initial.id), Some(1), &work)
        .unwrap();
    // Independently generated UUIDs and current clock instants are not an
    // equality promise. Existing identity/creation time and revision are.
    assert_eq!(updated.id, reference.updated.id);
    assert_eq!(updated.created_at, reference.updated.created_at);
    assert_eq!(updated.revision, reference.updated.revision);
    let updated_at: jiff::Timestamp = updated.updated_at.parse().unwrap();
    let created_at: jiff::Timestamp = updated.created_at.parse().unwrap();
    assert!(updated_at >= created_at);
    assert!(updated.result.is_none());
    assert!(updated.needs_refresh);
    assert_eq!(
        serde_json::to_value(&updated.definition).unwrap(),
        serde_json::to_value(reference.updated.definition).unwrap()
    );

    let mut errors = vec![
        (
            "stale-refresh",
            code(
                store
                    .refreshed_definition(&initial.id, 1, &work)
                    .unwrap_err(),
            ),
        ),
        (
            "stale-update",
            code(
                store
                    .save(&definition("Stale"), Some(&initial.id), Some(1), &work)
                    .unwrap_err(),
            ),
        ),
        (
            "stale-duplicate-with-blank-name",
            code(store.duplicate(&initial.id, 1, " ", &work).unwrap_err()),
        ),
        (
            "bad-paired-revision",
            code(
                store
                    .save(&definition("A"), Some(&initial.id), None, &work)
                    .unwrap_err(),
            ),
        ),
    ];
    let duplicate = store.duplicate(&initial.id, 2, "Copy", &work).unwrap();
    assert_ne!(duplicate.id, updated.id);
    assert_eq!(duplicate.revision, reference.duplicate.revision);
    assert_eq!(duplicate.id.len(), 32);
    assert_eq!(duplicate.id.as_bytes()[12], b'4');
    assert_eq!(
        serde_json::to_value(&duplicate.definition).unwrap(),
        serde_json::to_value(reference.duplicate.definition).unwrap()
    );
    assert!(duplicate.result.is_none());
    assert!(duplicate.needs_refresh);
    store.delete(&duplicate.id, 1, &work).unwrap();
    errors.push((
        "deleted-refresh",
        code(
            store
                .refreshed_definition(&duplicate.id, 1, &work)
                .unwrap_err(),
        ),
    ));
    assert_eq!(
        errors,
        reference
            .steps
            .iter()
            .map(|step| (step.name.as_str(), step.code.as_str()))
            .collect::<Vec<_>>()
    );
}

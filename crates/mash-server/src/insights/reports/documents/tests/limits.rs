use super::*;
use std::sync::atomic::Ordering;

#[test]
fn owned_envelope_capacity_coexists_with_nested_chart_validation_scratch() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let chart: mash_protocol::insights::reports::Definition = serde_json::from_value(serde_json::json!({
        "name":"Pinned", "analysis":{"action":"topics", "selection":{"projects":["p".repeat(1024 * 1024)]}}
    })).unwrap();
    let mut definition = definition();
    definition
        .sections
        .push(mash_protocol::insights::documents::ReportSection::Chart {
            id: "pinned".into(),
            chart_id: "a".repeat(32),
            chart_revision: 1,
            definition: Box::new(chart),
            enabled: true,
            width: mash_protocol::insights::documents::ReportSectionWidth::Normal,
        });
    let mut saved = SavedDocument {
        format_version: 1,
        id: "a".repeat(32),
        revision: 1,
        created_at: "old".into(),
        updated_at: "old".into(),
        definition,
    };
    saved.created_at.reserve_exact(3 * 1024 * 1024);
    let held = retained_bytes(&saved, &work).unwrap();
    // The full envelope and chart scratch each fit alone. Their combined
    // admission must fail, including unused capacity in the owned timestamp.
    let bounded = Work {
        max_bytes: held + 2 * 1024 * 1024,
        ..work
    };
    assert!(matches!(
        prepare(saved, "2026-12-18T12:00:00Z".parse().unwrap(), &bounded),
        Err(Error::Store(super::super::super::Error::Work(
            topics::Error::Budget
        )))
    ));
}

#[test]
fn retained_counter_charges_spare_scope_sections_and_pinned_chart_capacity() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut value = definition();
    let before = definition_bytes(&value, &work).unwrap();
    value.name.reserve_exact(4096);
    value.sections.reserve_exact(100);
    value.scope.nodes = Some(Vec::with_capacity(80));
    value
        .scope
        .nodes
        .as_mut()
        .unwrap()
        .push(String::with_capacity(4096));
    let mut chart: mash_protocol::insights::reports::Definition =
        serde_json::from_str(r#"{"name":"Pinned","sql":"SELECT 1"}"#).unwrap();
    chart.sql.as_mut().unwrap().reserve_exact(4096);
    value
        .sections
        .push(mash_protocol::insights::documents::ReportSection::Chart {
            id: "pinned".into(),
            chart_id: "a".repeat(32),
            chart_revision: 1,
            definition: Box::new(chart),
            enabled: true,
            width: mash_protocol::insights::documents::ReportSectionWidth::Normal,
        });
    let after = definition_bytes(&value, &work).unwrap();
    assert!(after > before + 8192);
    let exact = Work {
        max_bytes: after,
        ..work
    };
    assert_eq!(definition_bytes(&value, &exact).unwrap(), after);
    assert!(
        definition_bytes(
            &value,
            &Work {
                max_bytes: after - 1,
                ..work
            }
        )
        .is_err()
    );
}

#[test]
fn cancellation_deadline_and_decode_budget_propagate_without_writes() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path(), &work).unwrap();
    let first = store.save(&definition(), None, None, true, &work).unwrap();
    let raw = std::fs::read(store.directory.join(format!("{}.json", first.id))).unwrap();
    signal.store(true, Ordering::Relaxed);
    assert!(matches!(
        store.get(&first.id, None, &work),
        Err(Error::Store(super::super::super::Error::Work(
            topics::Error::Cancelled
        )))
    ));
    signal.store(false, Ordering::Relaxed);
    assert!(
        store
            .save(
                &definition(),
                Some(&first.id),
                Some(1),
                true,
                &Work {
                    deadline: Instant::now(),
                    ..work
                }
            )
            .is_err()
    );
    assert!(
        store
            .get(
                &first.id,
                None,
                &Work {
                    max_bytes: 4096,
                    ..work
                }
            )
            .is_err()
    );
    assert_eq!(
        std::fs::read(store.directory.join(format!("{}.json", first.id))).unwrap(),
        raw
    );
}

#[cfg(unix)]
#[test]
fn document_symlink_and_oversize_reads_are_rejected_without_following_or_rewriting() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path(), &work).unwrap();
    let id = "a".repeat(32);
    let path = store.directory.join(format!("{id}.json"));
    let outside = temp.path().join("outside");
    std::fs::write(&outside, b"unchanged").unwrap();
    std::os::unix::fs::symlink(&outside, &path).unwrap();
    assert!(store.get(&id, None, &work).is_err());
    assert_eq!(std::fs::read(&outside).unwrap(), b"unchanged");
    std::fs::remove_file(&path).unwrap();
    std::fs::File::create(&path)
        .unwrap()
        .set_len((MAX_BYTES + 1) as u64)
        .unwrap();
    assert!(store.get(&id, None, &work).is_err());
}

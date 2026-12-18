use super::*;

#[test]
fn maximal_identifier_lists_and_long_common_prefixes_match_original_canonical_scope() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let cases: serde_json::Value = serde_json::from_str(include_str!("../canonical.json")).unwrap();
    for case in cases.as_array().unwrap() {
        let mut actual: Definition = serde_json::from_value(case["input"].clone()).unwrap();
        shape::canonical(&mut actual, &work).unwrap();
        let expected: Definition = serde_json::from_value(case["value"].clone()).unwrap();
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(expected).unwrap(),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn preparation_preserves_filters_but_name_layout_and_questions_do_not_change_scope_identity() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path(), &work).unwrap();
    let mut definition = definition();
    definition.scope.projects = Some(vec![" B ".into(), "A".into(), "A".into()]);
    let saved = store.save(&definition, None, None, true, &work).unwrap();
    assert!(
        retained_bytes(&saved, &work).unwrap()
            >= definition_bytes(&saved.definition, &work).unwrap()
    );
    let now = "2026-12-18T12:00:00Z".parse().unwrap();
    let first = prepare(saved, now, &work).unwrap();
    let retained = prepared_bytes(&first, &work).unwrap();
    assert_eq!(
        prepared_bytes(
            &first,
            &Work {
                max_bytes: retained,
                ..work
            }
        )
        .unwrap(),
        retained
    );
    assert!(
        prepared_bytes(
            &first,
            &Work {
                max_bytes: retained - 1,
                ..work
            }
        )
        .is_err()
    );
    assert_eq!(
        first.report.definition.scope.projects,
        Some(vec![" B ".into(), "A".into()])
    );
    let mut next = first.report.clone();
    next.definition.name = "Changed title".into();
    next.definition.sections.reverse();
    let second = prepare(next, now, &work).unwrap();
    assert_eq!(first.scope_key, second.scope_key);
    assert!(
        matches!(resolve(&DateRange::Fixed { start: "2011-12-30".into(), through: "2011-12-30".into() }, "Pacific/Apia", now, &work), Err(Error::Period(error)) if matches!(error, crate::insights::reflection::Error::InvalidPeriod(_)))
    );
}

#[test]
fn document_quotas_and_size_refusals_do_not_replace_prior_files() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path(), &work).unwrap();
    let first = store.save(&definition(), None, None, true, &work).unwrap();
    let path = store.directory.join(format!("{}.json", first.id));
    let raw = std::fs::read(&path).unwrap();
    let mut large = definition();
    large.scope.projects = Some(vec!["x".repeat(MAX_BYTES)]);
    assert!(matches!(
        store.save(&large, Some(&first.id), Some(1), true, &work),
        Err(Error::Store(super::super::super::Error::Limit(_)))
    ));
    assert_eq!(std::fs::read(&path).unwrap(), raw);
    for index in 0..999 {
        std::fs::write(store.directory.join(format!("{index:032x}.json")), b"{}").unwrap();
    }
    assert!(matches!(
        store.save(&definition(), None, None, true, &work),
        Err(Error::Store(super::super::super::Error::Limit(_)))
    ));
    std::fs::write(store.directory.join("extra.json"), b"{}").unwrap();
    assert!(matches!(
        store.list(&work),
        Err(Error::Store(super::super::super::Error::Limit(_)))
    ));
}

#[test]
fn legacy_missing_version_and_scope_defaults_read_without_rewriting() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path(), &work).unwrap();
    let id = "a".repeat(32);
    let path = store.directory.join(format!("{id}.json"));
    let raw = serde_json::to_vec(&serde_json::json!({"id":id,"revision":1,"created_at":"old","updated_at":"old","definition":{"name":"Review","time_zone":"UTC"}})).unwrap();
    std::fs::write(&path, &raw).unwrap();
    let saved = store.get(&id, None, &work).unwrap();
    assert_eq!(saved.format_version, 1);
    assert_eq!(saved.definition.sections.len(), 14);
    assert_eq!(std::fs::read(&path).unwrap(), raw);
    for field in ["format_version", "revision", "id"] {
        let mut bad = serde_json::to_value(&saved).unwrap();
        bad[field] = match field {
            "id" => serde_json::json!("b".repeat(32)),
            _ => serde_json::json!(0),
        };
        std::fs::write(&path, serde_json::to_vec(&bad).unwrap()).unwrap();
        assert!(matches!(
            store.get(&id, None, &work),
            Err(Error::Store(super::super::super::Error::InvalidReport(_)))
        ));
    }
}

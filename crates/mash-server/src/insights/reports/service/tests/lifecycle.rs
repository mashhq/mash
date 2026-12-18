use super::*;

#[test]
fn report_service_definition_actions_use_real_store_without_running_history() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let saved = save(
        temp.path(),
        json!({"name":"Counts","sql":"SELECT 1"}),
        &work,
    );
    let path = temp.path().join(format!("{}.json", saved.id));
    let original = std::fs::read(&path).unwrap();
    let list = run(
        json!({"operation":"report","request":{"action":"list"}}),
        temp.path(),
        &work,
    );
    assert_eq!(list.reports[0].id, saved.id);
    let inspected = inspect(
        serde_json::from_value(id_action(&saved, "get")).unwrap(),
        temp.path(),
        now(),
        &work,
    )
    .unwrap();
    assert!(inspected.resolved_query.is_none());
    assert!(inspected.reports[0].result.is_none());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let duplicate = run(json!({"operation":"report","request":{"action":"duplicate","id":saved.id,"expected_revision":1,"name":"Copy"}}),temp.path(),&work).reports.remove(0);
    assert_ne!(saved.id, duplicate.id);
    assert_eq!(duplicate.definition.name, "Copy");
    let deleted = run(
        json!({"operation":"report","request":id_action(&duplicate,"delete")}),
        temp.path(),
        &work,
    );
    assert_eq!(deleted.deleted.as_deref(), Some(duplicate.id.as_str()));
    let encoded = encode(&inspected, &work).unwrap();
    let value: Value = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(value["result"]["reports"][0]["id"], saved.id);
}

#[test]
fn report_service_calendar_keeps_python_dst_fixed_and_rolling_bounds() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    for period in [
        json!({"mode":"fixed","start":"2025-03-30","end":"2025-03-31"}),
        json!({"mode":"rolling","days":1}),
    ] {
        let saved = save(
            temp.path(),
            json!({"name":"DST","sql":"SELECT $from,$to","time_zone":"Europe/Berlin","period":period,"parameters":{"from":"overridden","x":1}}),
            &work,
        );
        let inspected = inspect(
            serde_json::from_value(id_action(&saved, "refresh")).unwrap(),
            temp.path(),
            now(),
            &work,
        )
        .unwrap();
        let query = inspected.resolved_query.unwrap();
        assert_eq!(
            query.parameters["from"],
            Scalar::Text("2025-03-30T00:00:00+01:00".into())
        );
        assert_eq!(
            query.parameters["to"],
            Scalar::Text("2025-03-31T00:00:00+02:00".into())
        );
        assert_eq!(query.parameters["x"], Scalar::Integer(1));
        assert_eq!(inspected.resolved_revision, Some(1));
    }
}

#[test]
fn report_service_retired_reads_do_not_fit_and_explicit_refresh_preserves_precedence() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let saved = save(
        temp.path(),
        json!({"name":"Old","analysis":{"action":"topics"},"refresh":"on_open"}),
        &work,
    );
    let path = temp.path().join(format!("{}.json", saved.id));
    let raw = std::fs::read(&path).unwrap();
    let read = run(
        json!({"operation":"report","request":id_action(&saved,"get")}),
        temp.path(),
        &work,
    );
    assert!(read.reports[0].result.is_none());
    assert!(read.resolved_analysis.is_none());
    let no_data = request(
        json!({"operation":"report","request":id_action(&saved,"refresh")}),
        &work,
    );
    assert!(matches!(
        error(execute(no_data, temp.path(), now(), &work)),
        Error::DatasetRequired
    ));
    let supplied = request(
        json!({"operation":"report","request":id_action(&saved,"refresh"),"dataset":{"source_revision":"r","sources":[]}}),
        &work,
    );
    assert!(matches!(
        error(execute(supplied, temp.path(), now(), &work)),
        Error::Retired
    ));
    assert_eq!(std::fs::read(&path).unwrap(), raw);
}

#[test]
fn report_service_analysis_handoff_keeps_untrusted_claim_and_original_presentation() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let saved = save(
        temp.path(),
        json!({"name":"Named","analysis":{"action":"topics","controls":{"categories":[{"id":"a","name":"A","description":"Description"}]}},"analysis_presentation":{"labels":[{"signature":"old","label":"Mine"}]}}),
        &work,
    );
    let input = request(
        json!({"operation":"report","request":id_action(&saved,"refresh"),"dataset":{"source_revision":"r","sources":[]},"embedding_batch":{"vectors":[],"dimensions":1,"recipe":"untrusted","model":"untrusted","device":"cpu"}}),
        &work,
    );
    let Outcome::NeedsAnalysis(handoff) = execute(input, temp.path(), now(), &work).unwrap() else {
        panic!("missing handoff")
    };
    assert_eq!(
        handoff.report.definition.analysis_presentation.labels[0].label,
        "Mine"
    );
    assert_eq!(handoff.options.controls.categories[0].id, "a");
    assert_eq!(
        handoff.embedding_batch.as_ref().unwrap().recipe,
        "untrusted"
    );
    assert!(handoff.claim.retained_bytes(&work).unwrap() > 0);
    assert!(handoff_bytes(&handoff, &work).unwrap() > 0);
}

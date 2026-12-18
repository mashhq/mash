use super::*;

#[test]
fn report_legacy_materializations_validate_then_discard_without_rounding_or_rewriting() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temp = tempfile::tempdir().unwrap();
    for (agent, integer) in [
        ("future-agent", 1_u64),
        ("codex", u64::MAX),
        ("future-agent", u64::MAX),
    ] {
        let saved = save(
            temp.path(),
            json!({"name":"Legacy","sql":"SELECT 1"}),
            &work,
        );
        let path = temp.path().join(format!("{}.json", saved.id));
        let mut disk: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let result = json!({"columns":[{"name":"n","type":"BIGINT"}],"rows":[[integer]],"provenance":{"source_revision":"legacy","sources":[],"sql":"SELECT 1","parameters":{},"executed_at":"descriptive","scope":{"agents":[agent]}}});
        disk["result"] = result.clone();
        let raw = serde_json::to_vec(&disk).unwrap();
        std::fs::write(&path, &raw).unwrap();
        let reopened = Store::open(temp.path(), &work)
            .unwrap()
            .get(&saved.id, &work)
            .unwrap();
        assert!(reopened.result.is_none());
        assert!(reopened.needs_refresh);
        assert_eq!(
            serde_json::to_value(&reopened.definition).unwrap(),
            serde_json::to_value(&saved.definition).unwrap()
        );
        let ignored = run(
            json!({"operation":"report","request":id_action(&saved,"get"),"query_result":result}),
            temp.path(),
            &work,
        );
        assert!(ignored.reports[0].result.is_none());
        assert_eq!(std::fs::read(&path).unwrap(), raw);
    }
}

#[test]
fn report_legacy_malformed_results_still_refuse_without_rewriting() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temp = tempfile::tempdir().unwrap();
    let saved = save(
        temp.path(),
        json!({"name":"Legacy","sql":"SELECT 1"}),
        &work,
    );
    let path = temp.path().join(format!("{}.json", saved.id));
    let mut disk: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    disk["result"] = json!({"columns":[],"rows":[[{"not":"scalar"}]],"provenance":{"source_revision":"r","sources":[],"sql":"SELECT 1","parameters":{},"executed_at":"t"}});
    let raw = serde_json::to_vec(&disk).unwrap();
    std::fs::write(&path, &raw).unwrap();
    assert!(
        Store::open(temp.path(), &work)
            .unwrap()
            .get(&saved.id, &work)
            .is_err()
    );
    assert_eq!(std::fs::read(&path).unwrap(), raw);
}

#[test]
fn report_ignored_resolved_query_retains_unknown_vocabulary_until_actual_use() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temp = tempfile::tempdir().unwrap();
    let saved = save(
        temp.path(),
        json!({"name":"Manual","sql":"SELECT 1"}),
        &work,
    );
    let mut payload = json!({"operation":"report","request":id_action(&saved,"get"),"resolved_query":{"sql":"SELECT 1","selection":{"agents":["future-agent"]}}});
    assert!(
        run(payload.clone(), temp.path(), &work).reports[0]
            .result
            .is_none()
    );
    let mut negative = payload.clone();
    negative["resolved_revision"] = json!(-1);
    assert!(matches!(
        error(execute(request(negative, &work), temp.path(), now(), &work)),
        Error::Store(super::super::super::Error::Conflict)
    ));
    let list = run(
        json!({"operation":"report","request":{"action":"list"},"resolved_revision":-1}),
        temp.path(),
        &work,
    );
    assert_eq!(list.reports.len(), 1);
    payload["request"] = id_action(&saved, "refresh");
    assert!(matches!(
        error(execute(
            request(payload.clone(), &work),
            temp.path(),
            now(),
            &work
        )),
        Error::QueryRequired
    ));
    payload["resolved_revision"] = json!(1);
    payload["query_result"] =
        refresh(temp.path(), &saved, json!([[1]]), &work)["query_result"].clone();
    assert!(matches!(
        error(execute(request(payload, &work), temp.path(), now(), &work)),
        Error::UnknownSelection
    ));
}

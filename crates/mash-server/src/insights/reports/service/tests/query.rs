use super::*;

#[test]
fn report_query_refresh_returns_transient_exact_rows_and_does_not_save_results() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let saved = save(temp.path(), json!({"name":"N","sql":"SELECT 1"}), &work);
    let path = temp.path().join(format!("{}.json", saved.id));
    let original = std::fs::read(&path).unwrap();
    let refreshed = run(
        refresh(
            temp.path(),
            &saved,
            json!([[9_007_199_254_740_993_i64], ["1.0000000000000000001"]]),
            &work,
        ),
        temp.path(),
        &work,
    );
    let mash_protocol::insights::reports::ReportResult::Query(result) =
        refreshed.reports[0].result.as_ref().unwrap()
    else {
        panic!()
    };
    assert_eq!(result.rows[0][0], Scalar::Integer(9_007_199_254_740_993));
    assert_eq!(
        result.rows[1][0],
        Scalar::Text("1.0000000000000000001".into())
    );
    assert!(!refreshed.reports[0].needs_refresh);
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let read = run(
        json!({"operation":"report","request":id_action(&saved,"get")}),
        temp.path(),
        &work,
    );
    assert!(read.reports[0].result.is_none());
    assert!(read.reports[0].needs_refresh);
}

#[test]
fn report_query_refresh_checks_revision_definition_and_all_provenance_fields() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let saved = save(
        temp.path(),
        json!({"name":"N","sql":"SELECT 1","parameters":{"x":1}}),
        &work,
    );
    for field in ["sql", "parameters", "scope"] {
        let mut payload = refresh(temp.path(), &saved, json!([[1]]), &work);
        payload["query_result"]["provenance"][field] = match field {
            "sql" => json!("other"),
            "parameters" => json!({"x":2}),
            _ => json!({"sources":["other"]}),
        };
        assert!(matches!(
            error(execute(request(payload, &work), temp.path(), now(), &work)),
            Error::ResultMismatch
        ));
    }
    let mut payload = refresh(temp.path(), &saved, json!([[1]]), &work);
    payload["resolved_query"]["sql"] = json!("other");
    assert!(matches!(
        error(execute(request(payload, &work), temp.path(), now(), &work)),
        Error::ReportConflict
    ));
    let payload = refresh(temp.path(), &saved, json!([[1]]), &work);
    Store::open(temp.path(), &work)
        .unwrap()
        .save(&saved.definition, Some(&saved.id), Some(1), &work)
        .unwrap();
    assert!(matches!(
        error(execute(request(payload, &work), temp.path(), now(), &work)),
        Error::Store(super::super::super::Error::Conflict)
    ));
}

#[test]
fn report_query_validates_late_rows_before_trimming_and_admits_spare_capacities() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let saved = save(
        temp.path(),
        json!({"name":"Bars","sql":"SELECT 1","chart":{"type":"bar","x":"n","y":"n"}}),
        &work,
    );
    let mut payload = refresh(temp.path(), &saved, json!([[1], [2], ["invalid"]]), &work);
    payload["resolved_query"]["limits"]["max_bytes"] = json!(1024);
    assert!(matches!(
        error(execute(request(payload, &work), temp.path(), now(), &work)),
        Error::InvalidChart
    ));
    let mut value = request(
        json!({"operation":"report","request":{"action":"get","id":saved.id}}),
        &work,
    );
    if let Action::Get { id } = &mut value.action {
        id.reserve_exact(100_000);
    }
    let small = Work {
        max_bytes: 50_000,
        ..work
    };
    assert!(matches!(
        error(execute(value, temp.path(), now(), &small)),
        Error::Store(super::super::super::Error::Work(topics::Error::Budget))
    ));
}

#[test]
fn report_query_parameters_use_python_numeric_equality_without_integer_rounding() {
    assert!(compare::scalar(&Scalar::Integer(1), &Scalar::Number(1.0)));
    assert!(compare::scalar(&Scalar::Boolean(true), &Scalar::Integer(1)));
    assert!(!compare::scalar(
        &Scalar::Integer(i64::MAX),
        &Scalar::Number(9_223_372_036_854_775_808.0)
    ));
    assert!(!compare::scalar(
        &Scalar::Integer(9_007_199_254_740_993),
        &Scalar::Number(9_007_199_254_740_992.0)
    ));
    assert!(compare::scalar(
        &Scalar::Integer(i64::MIN),
        &Scalar::Number(-9_223_372_036_854_775_808.0)
    ));
    assert!(!compare::scalar(
        &Scalar::Integer(-1),
        &Scalar::Number(-1.5)
    ));
}

#[test]
fn report_query_output_tail_limit_is_full_query_envelope_and_keeps_max_rows_behavior() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let saved = save(temp.path(), json!({"name":"Text","sql":"SELECT 1"}), &work);
    let mut payload = refresh(
        temp.path(),
        &saved,
        json!(vec![vec!["x".repeat(300)]; 10]),
        &work,
    );
    payload["resolved_query"]["limits"]["max_bytes"] = json!(1024);
    payload["resolved_query"]["limits"]["max_rows"] = json!(1);
    let response = run(payload, temp.path(), &work);
    let mash_protocol::insights::reports::ReportResult::Query(result) =
        response.reports[0].result.as_ref().unwrap()
    else {
        panic!()
    };
    assert!(result.truncated);
    assert!(result.rows.len() > 1 && result.rows.len() < 10);
    assert!(
        serde_json::to_vec(&json!({"ok":true,"result":result}))
            .unwrap()
            .len()
            <= 1024
    );
}

#[test]
fn report_service_interrupted_work_never_opens_store_or_encodes_partial_output() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temp = tempfile::tempdir().unwrap();
    let input = request(
        json!({"operation":"report","request":{"action":"list"}}),
        &work,
    );
    let root = temp.path().join("absent");
    signal.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(matches!(
        error(execute(input, &root, now(), &work)),
        Error::Store(super::super::super::Error::Work(topics::Error::Cancelled))
    ));
    assert!(!root.exists());
}

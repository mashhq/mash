use super::*;

#[test]
fn history_evidence_statements_pass_service_validation() {
    let resume = Request::Resume(Resume {
        project: Some("example/repo".to_owned()),
        chat: None,
        nodes: None,
        after_ms: None,
        before_ms: Some(1_800_000_000_000),
    });
    let failure = Request::Failure(Failure {
        chat: Chat {
            chat_id: "chat".to_owned(),
            node: "desktop".to_owned(),
        },
        tool: Some("cargo".to_owned()),
        after_ms: None,
        before_ms: Some(1_800_000_000_000),
    });
    let mut current = resume.clone();
    if let Request::Resume(resume) = &mut current {
        resume.before_ms = None;
    }
    for request in [resume, current, failure] {
        let query = build(request, 1_800_000_000_100).unwrap();
        query.validate().unwrap();
        let names: Vec<_> = query.parameters.keys().cloned().collect();
        crate::analytics::sql::check(&query.sql, &names)
            .unwrap_or_else(|error| panic!("{}: {}", query.sql, error.error.message));
    }
}

#[test]
fn replay_uses_the_caller_cutoff_and_skips_annotations_written_after_it() {
    let request = Request::Resume(Resume {
        project: Some("example/repo".to_owned()),
        chat: None,
        nodes: Some(vec!["desktop".to_owned()]),
        after_ms: None,
        before_ms: Some(1_800_000_000_000),
    });
    let query = build(request, 1_800_000_000_100).unwrap();
    assert!(!query.sql.contains("annotation_facts"));
    let scope = query.selection.unwrap();
    assert_eq!(scope.end, Some(1_800_000_000_000));
    assert_eq!(scope.start, Some(1_800_000_000_000 - FORTNIGHT_MS));
    assert!(scope.exclude_subagents);
    assert_eq!(scope.projects, Some(vec!["example/repo".to_owned()]));
    assert_eq!(query.nodes, Some(vec!["desktop".to_owned()]));
}

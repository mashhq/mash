use super::*;

#[test]
fn history_evidence_statements_pass_service_validation() {
    let resume = Resume {
        project: Some("example/repo".to_owned()),
        chat: None,
        nodes: None,
        after_ms: None,
        before_ms: Some(1_800_000_000_000),
    };
    let failure = Conversation::Failure(Failure {
        chat: Chat {
            chat_id: "chat".to_owned(),
            node: "desktop".to_owned(),
        },
        tool: Some("cargo".to_owned()),
        after_ms: None,
        before_ms: Some(1_800_000_000_000),
    });
    let current = Conversation::Resume(Resume {
        before_ms: None,
        ..resume.clone()
    });
    let conversations = [Conversation::Resume(resume), current, failure]
        .map(|request| request.query(1_800_000_000_100, true).unwrap());
    for query in conversations
        .into_iter()
        .chain([decisions::statement(), changes::statement()])
    {
        query.validate().unwrap();
        let names: Vec<_> = query.parameters.keys().cloned().collect();
        crate::analytics::sql::check(&query.sql, &names)
            .unwrap_or_else(|error| panic!("{}: {}", query.sql, error.error.message));
    }
}

#[test]
fn replay_uses_the_caller_cutoff_and_skips_annotations_written_after_it() {
    let request = Conversation::Resume(Resume {
        project: Some("example/repo".to_owned()),
        chat: None,
        nodes: Some(vec!["desktop".to_owned()]),
        after_ms: None,
        before_ms: Some(1_800_000_000_000),
    });
    let query = request.query(1_800_000_000_100, true).unwrap();
    assert!(!query.sql.contains("annotation_facts"));
    let scope = query.selection.unwrap();
    assert_eq!(scope.end, Some(1_800_000_000_000));
    assert_eq!(
        scope.start,
        Some(1_800_000_000_000 - 14 * 24 * 60 * 60 * 1000)
    );
    assert!(scope.exclude_subagents);
    assert_eq!(scope.projects, Some(vec!["example/repo".to_owned()]));
    assert_eq!(query.nodes, Some(vec!["desktop".to_owned()]));
}

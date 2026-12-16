use super::*;

fn t(value: &str) -> Scalar {
    Scalar::Text(value.into())
}

fn focus() -> Request {
    Request {
        focus: NodeRef {
            kind: NodeKind::Chat,
            scope: "laptop".into(),
            key: "c1".into(),
        },
        nodes: None,
        scope: None,
        limit: Some(1),
        kinds: None,
    }
}

/// A row as NEIGHBOURHOOD returns it.
fn row(relation: &str, outward: bool, kind: &str, key: &str, total: i64) -> Vec<Scalar> {
    vec![
        t(relation),
        Scalar::Null,
        Scalar::Boolean(outward),
        t(kind),
        Scalar::Text(String::new()),
        t(key),
        t("laptop"),
        t("c1"),
        t("m1"),
        Scalar::Integer(total),
        t("Label"),
        Scalar::Null,
        Scalar::Null,
        Scalar::Integer(3),
        Scalar::Null,
        Scalar::Integer(1_700_000_000_000),
    ]
}

#[test]
fn links_keep_their_direction_evidence_and_what_was_left_out() {
    let rows = [
        row("in_project", true, "project", "github.com/o/r", 1),
        row("cites", false, "memory", "r1", 4),
    ];
    let answer = assemble(&focus(), &rows);
    assert_eq!(answer.nodes.len(), 2);
    let project = &answer.edges[0];
    assert_eq!(project.from, focus().focus);
    assert_eq!(project.to.kind, NodeKind::Project);
    let cites = &answer.edges[1];
    assert_eq!(cites.to, focus().focus);
    assert_eq!(cites.from.kind, NodeKind::Memory);
    assert_eq!(
        cites.evidence.as_ref().unwrap().message_id.as_deref(),
        Some("m1")
    );
    assert_eq!(
        answer.more,
        [More {
            relation: Relation::Cites,
            kind: NodeKind::Memory,
            outward: false,
            shown: 1,
            total: 4,
        }]
    );
    let project_node = answer
        .nodes
        .iter()
        .find(|node| node.id.kind == NodeKind::Project)
        .unwrap();
    assert_eq!(project_node.chats, Some(3));
    assert_eq!(project_node.at, Some(1_700_000_000_000));
}

#[test]
fn kinds_not_asked_for_are_left_out_with_their_counts() {
    let mut request = focus();
    request.kinds = Some(vec![NodeKind::Project]);
    let rows = [
        row("in_project", true, "project", "p", 1),
        row("cites", false, "memory", "r1", 4),
        row("bogus", false, "memory", "r2", 1),
    ];
    let answer = assemble(&request, &rows);
    assert_eq!(answer.edges.len(), 1);
    assert_eq!(answer.more, []);
}

#[test]
fn a_node_row_reads_back() {
    let found = node(&[
        t("pull_request"),
        Scalar::Text(String::new()),
        t("github.com/o/r#3"),
        t("github.com/o/r#3"),
        Scalar::Null,
        Scalar::Null,
        Scalar::Integer(2),
        Scalar::Null,
        Scalar::Null,
    ])
    .unwrap();
    assert_eq!(found.id.kind, NodeKind::PullRequest);
    assert_eq!(found.chats, Some(2));
    assert!(node(&[t("nothing")]).is_none());
}

//! Every read the service builds is one the analytics checker accepts, with
//! every value bound and used.
use super::*;
use crate::history::analytics::sql;

fn checked(read: &Read) {
    let names: Vec<String> = read.parameters.keys().cloned().collect();
    if let Err(error) = sql::check(&read.sql, &names) {
        panic!("{}\n{}", error.error.message, read.sql);
    }
}

fn node(kind: NodeKind) -> NodeRef {
    NodeRef {
        kind,
        scope: "laptop".into(),
        key: "k".into(),
    }
}

#[test]
fn every_kind_of_node_has_links_labels_and_finds_the_checker_accepts() {
    for kind in NodeKind::ALL {
        let read = links(&node(kind), 12);
        checked(&read);
        assert!(read.sql.contains("rank <="), "{kind:?}");
    }
    let all: Vec<NodeRef> = NodeKind::ALL.into_iter().map(node).collect();
    checked(&labels(&all).unwrap());
    assert!(labels(&[]).is_none());
    checked(&find("pg", &NodeKind::ALL, 20).unwrap());
    checked(&find("pg", &[NodeKind::File], 20).unwrap());
    assert!(find("pg", &[], 20).is_none());
}

#[test]
fn a_node_key_is_bound_never_written_into_the_statement() {
    let hostile = NodeRef {
        kind: NodeKind::File,
        scope: "repo'; --".into(),
        key: "a' OR '1'='1".into(),
    };
    let read = links(&hostile, 5);
    assert!(!read.sql.contains("OR '1'"));
    assert!(
        read.parameters
            .values()
            .any(|value| *value == Scalar::Text("a' OR '1'='1".into()))
    );
}

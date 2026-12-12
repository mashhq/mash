use super::*;
use crate::history::analytics::parameters;
use std::collections::BTreeMap;

fn checked(sql: &str, parameters: &[&str]) -> CheckedQuery {
    let mut request = crate::history::analytics::tests::query(sql);
    request.parameters = parameters
        .iter()
        .map(|name| {
            (
                (*name).to_owned(),
                crate::history::analytics::Scalar::Integer(1),
            )
        })
        .collect::<BTreeMap<_, _>>();
    parameters::check(&request).unwrap()
}

fn sent<'a>(written: &'a str, checked: &'a CheckedQuery) -> Sent<'a> {
    Sent {
        written,
        checked,
        offset: 0,
        timeout_ms: 10_000,
    }
}

#[test]
fn analytics_errors_classify_by_sqlstate_class() {
    for (code, expected) in [
        ("42703", Class::Mistake),
        ("42P01", Class::Mistake),
        ("42883", Class::Mistake),
        ("42601", Class::Mistake),
        ("42804", Class::Mistake),
        ("0A000", Class::Mistake),
        ("22012", Class::Data),
        ("22P02", Class::Data),
        ("57014", Class::Timeout),
        ("42501", Class::Denied),
        ("53200", Class::Resource),
        ("54001", Class::Resource),
        // Transient and server failures keep their own classification.
        ("08006", Class::Other),
        ("40001", Class::Other),
        ("53300", Class::Other),
        ("57P01", Class::Other),
        ("XX000", Class::Other),
    ] {
        assert_eq!(class(code), expected, "{code}");
    }
}

#[test]
fn analytics_errors_name_relations_ctes_and_parameters_as_written() {
    let written =
        "WITH recent AS (SELECT * FROM chats WHERE started_at > $since) SELECT * FROM recent";
    let checked = checked(written, &["since"]);
    let sent = sent(written, &checked);
    assert_eq!(
        public(
            "relation \"mash_query_data_chats\" and \"mash_query_cte_0\" and $3",
            &sent
        )
        .as_deref(),
        Some("relation \"chats\" and \"recent\" and $since")
    );
    for internal in [
        "column mash_query_nodes.group_id does not exist",
        "relation \"mash_analytics_v1.chats\" does not exist",
        "permission denied for schema mash",
        "relation mash.history_messages",
        "role \"mash_analytics_reader\"",
        "function pg_sleep(integer)",
        "parameter $1",
        "parameter $2",
    ] {
        assert_eq!(public(internal, &sent), None, "{internal}");
    }
    // A column the views publish is not an internal name.
    assert!(public("column \"mash_version\" of usage", &sent).is_some());
}

#[test]
fn analytics_errors_point_into_the_query_as_written() {
    let written = "select provider,\n  agent from chats\nwhere provider = 'x'";
    let checked = checked(written, &[]);
    let sent = sent(written, &checked);
    let first = checked.sql.find("provider").unwrap();
    let second = checked.sql.rfind("provider").unwrap();
    let index = |byte: usize| checked.sql[..byte].chars().count();
    assert_eq!(
        locate(index(first), &sent),
        Some(("provider".into(), " (line 1, column 8)".into()))
    );
    assert_eq!(
        locate(index(second), &sent),
        Some(("provider".into(), " (line 3, column 7)".into()))
    );
    let table = checked.sql.find("mash_query_data_chats").unwrap();
    assert_eq!(
        locate(index(table), &sent),
        Some(("chats".into(), " (line 2, column 14)".into()))
    );
}

#[test]
fn analytics_errors_suggest_where_a_missing_column_is() {
    let written = "SELECT created_at, provider FROM chats";
    let checked = checked(written, &[]);
    let sent = sent(written, &checked);
    let created = columns("created_at", &sent);
    assert!(
        created.starts_with("created_at is a column of messages, turns"),
        "{created}"
    );
    assert!(
        created.contains("chats has columns: source_id, id, agent,"),
        "{created}"
    );
    assert!(created.contains("started_at"), "{created}");
    let misspelt = columns("chats.agnet", &sent);
    assert!(
        misspelt.starts_with("Did you mean agent? chats has columns:"),
        "{misspelt}"
    );
    let unknown = columns("provider", &sent);
    assert!(unknown.starts_with("chats has columns:"), "{unknown}");
}

#[test]
fn analytics_errors_find_near_names_only() {
    let tables = crate::history::analytics::sql::TABLES;
    assert_eq!(closest("chat", tables.iter().copied()), Some("chats"));
    assert_eq!(closest("mesages", tables.iter().copied()), Some("messages"));
    assert_eq!(closest("provider", tables.iter().copied()), None);
    assert_eq!(closest("chats", tables.iter().copied()), None);
}

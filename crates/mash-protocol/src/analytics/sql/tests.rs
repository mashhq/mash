use super::check;

#[test]
fn analytics_sql_identifies_tool_relations_through_nested_queries() {
    for sql in [
        "SELECT count(*) FROM tool_calls",
        "WITH measured AS (SELECT * FROM \"tool_calls\") SELECT * FROM measured",
        "SELECT 1 WHERE EXISTS (SELECT 1 FROM TOOL_CALLS)",
    ] {
        assert!(check(sql, &[]).unwrap().uses_tool_calls, "missed {sql}");
    }
    for sql in [
        "SELECT 'tool_calls' AS tool_calls FROM messages",
        "WITH measurements AS (SELECT 1 AS tool_calls) SELECT * FROM measurements",
        "SELECT count(*) FROM turns",
    ] {
        assert!(!check(sql, &[]).unwrap().uses_tool_calls, "matched {sql}");
    }
}

#[test]
fn analytics_sql_supports_aggregates_windows_and_named_parameters() {
    let checked = check(
        "WITH activity AS (SELECT source_id, chat_id, created_at,
         lag(created_at) OVER (PARTITION BY source_id, chat_id ORDER BY created_at) AS prior
         FROM messages WHERE role=$role)
         SELECT source_id, count(*) AS prompts, avg(extract(epoch FROM created_at-prior)) AS gap
         FROM activity GROUP BY source_id ORDER BY prompts DESC",
        &["role".to_owned()],
    )
    .unwrap();
    assert!(
        checked
            .sql
            .contains("mash_query_data_messages AS \"messages\"")
    );
    assert!(checked.sql.contains("mash_query_cte_0 AS"));
    assert!(checked.sql.contains("role = $3"));
    assert_eq!(checked.parameters, ["role"]);
}

#[test]
fn analytics_sql_rejects_mutation_and_escape_routes() {
    for sql in [
        "DELETE FROM messages",
        "SELECT 1; SELECT 2",
        "SELECT * INTO stolen FROM messages",
        "WITH changed AS (DELETE FROM messages RETURNING *) SELECT * FROM changed",
        "SELECT * FROM messages FOR UPDATE",
        "SELECT * FROM mash.messages",
        "SELECT * FROM pg_catalog.pg_authid",
        "SELECT * FROM information_schema.tables",
        "SELECT * FROM pg_authid",
        "SELECT * FROM read_csv('/private')",
        "SELECT pg_read_file('/private')",
        "SELECT pg_catalog.pg_read_file('/private')",
        "SELECT set_config('search_path','public',false)",
        "SELECT pg_sleep(30)",
        "SELECT nextval('sequence')",
        "SELECT dblink('secret','select 1')",
        "SELECT 'secret'::custom_type",
        "SELECT 'messages'::regclass",
        "SELECT 1 OPERATOR(public.+) 2",
        "SELECT * FROM messages WHERE source_id=$1",
        "WITH messages AS (SELECT 1) SELECT * FROM messages",
        "WITH RECURSIVE recurse AS (SELECT 1) SELECT * FROM recurse",
    ] {
        assert!(check(sql, &[]).is_err(), "accepted {sql}");
    }
}

#[test]
fn analytics_sql_cte_names_cannot_resolve_to_system_relations() {
    let checked = check(
        "WITH unrelated AS (WITH pg_authid AS (SELECT 1 AS x) SELECT * FROM pg_authid)
         SELECT * FROM pg_authid",
        &[],
    )
    .unwrap();
    // The out-of-scope name becomes an unavailable generated relation. The
    // executor's pg_catalog search_path cannot resolve it to the real catalog.
    assert!(!checked.sql.contains("FROM pg_authid"));
    assert!(checked.sql.contains("mash_query_cte_1"));
}

#[test]
fn analytics_sql_reuses_parameters_and_preserves_literal_text() {
    let checked = check(
        "SELECT '$key' AS literal FROM chats WHERE id=$key OR title=$key",
        &["key".into()],
    )
    .unwrap();
    assert!(checked.sql.contains("'$key'"));
    assert_eq!(checked.sql.matches("$3").count(), 2);
    assert_eq!(checked.parameters, ["key"]);
    assert!(check("SELECT 1", &["unused".into()]).is_err());
    assert!(check("SELECT $missing", &[]).is_err());
}

//! Codex chats stored before their tool items were named get names when the
//! service derives their tool activity again.
use super::{
    Scalar, SourceQuery,
    tests::{fixture, query},
};
use crate::{
    history::tests::{chat, message},
    role::Role,
    tools::Activity,
};

type Stored = (String, Option<String>, Option<String>, String);

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_codex_tool_rows_are_named_from_stored_envelopes() {
    let (store, identity) = fixture().await;
    let chat = chat();
    let mut shell = message("shell", 0, Role::Assistant);
    shell.content =
        r#"{"type":"commandExecution","command":"ls","status":"completed","durationMs":12}"#.into();
    shell.projection = String::new();
    // An earlier client stored the call without a name.
    shell.tools = Activity::call(None, Some("shell"), None);
    let mut search = message("search", 1, Role::Assistant);
    search.content = r#"{"type":"mcpToolCall","server":"mash","tool":"search","status":"completed","arguments":{}}"#.into();
    search.projection = String::new();
    search.tools = Activity::call(Some("search"), Some("search"), None);
    let mut output = message("output", 2, Role::Tool);
    output.content = r#"{"type":"functionCallOutput","name":"list_artifacts","namespace":"codex_app","output":"none"}"#.into();
    output.projection = String::new();
    output.tools = Activity::result(Some("output"), None);
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, &identity, &chat, &[shell, search, output])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let rows: Vec<Stored> = sqlx::query_as(
        "SELECT id,tool_name,tool_kind,pairing_status FROM mash.tool_activity
         WHERE group_id=$1 AND node_id=$2 ORDER BY id",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_all(&store.pool)
    .await
    .unwrap();
    let text = |value: &str| Some(value.to_owned());
    assert_eq!(
        rows,
        [
            (
                "output:result:0".into(),
                text("list_artifacts"),
                None,
                "result_only".into()
            ),
            (
                "search:call:0".into(),
                text("search"),
                text("mcpToolCall"),
                "call_only".into()
            ),
            (
                "shell:call:0".into(),
                text("commandExecution"),
                text("commandExecution"),
                "call_only".into()
            ),
        ]
    );

    // The analytical reader and the dataset keep the names, the output's too.
    let allowed = [identity.node_id.clone()];
    let read = store
        .analyze(
            &identity,
            &allowed,
            &query("SELECT tool_name FROM tool_calls ORDER BY id"),
        )
        .await
        .unwrap();
    let cell = |value: &str| vec![Scalar::Text(value.into())];
    assert_eq!(
        read.rows,
        [
            cell("list_artifacts"),
            cell("search"),
            cell("commandExecution")
        ]
    );
    let dataset = store
        .analytics_source(&identity, &allowed, &SourceQuery::default())
        .await
        .unwrap();
    let mut sorted = dataset
        .tool_calls
        .iter()
        .map(|row| row.tool_name.as_deref().unwrap())
        .collect::<Vec<_>>();
    sorted.sort_unstable();
    assert_eq!(sorted, ["commandExecution", "list_artifacts", "search"]);
}

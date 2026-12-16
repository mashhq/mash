//! Tool durations estimated from message timestamps, as written and as read.
use super::{Scalar, Selection, SourceQuery, ToolCall, tests::fixture, tests::query};
use crate::{
    history::{HistoryStore, tests::message},
    message_context::MessageContext,
    provider::Provider,
    role::Role,
    shared::server::Identity,
    tools::{Activity, DurationSource, Execution},
};
use mash_silver::tool_activity::DurationStatus;

type Stored = (
    String,
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<String>,
    String,
    Option<String>,
);

/// A Claude Code chat: a prompt, a call and its result, a call whose runtime
/// the agent recorded, and a call whose message has no timestamp.
async fn write(store: &HistoryStore, identity: &Identity) {
    let mut chat = crate::history::tests::chat();
    chat.id = "claude".into();
    chat.provider = Provider::ClaudeCode;
    let mut messages = vec![message("prompt", 0, Role::User)];
    messages[0].context = MessageContext::Root;
    for (index, (name, called_at, returned_at, recorded)) in [
        ("derived", Some(2_000), Some(5_000), None),
        ("measured", Some(6_000), Some(9_000), Some(40)),
        ("undated", None, Some(9_500), None),
    ]
    .into_iter()
    .enumerate()
    {
        let ordinal = i64::try_from(index).unwrap() * 2 + 1;
        let mut call = message(&format!("{name}-call"), ordinal, Role::Assistant);
        call.context = MessageContext::Parent {
            id: messages.last().unwrap().id.clone(),
        };
        call.created_at = called_at;
        call.projection = String::new();
        call.tools = Activity::call(Some("Bash"), Some(name), None);
        let mut result = message(&format!("{name}-result"), ordinal + 1, Role::Tool);
        result.context = MessageContext::Parent {
            id: call.id.clone(),
        };
        result.created_at = returned_at;
        result.projection = String::new();
        result.tools = Activity::result(Some(name), Some(false));
        result.tools.tool_results[0].execution = Execution::provider(None, recorded).present();
        messages.extend([call, result]);
    }
    for message in &mut messages {
        message.chat_id.clone_from(&chat.id);
    }
    let mut transaction = store.write(identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, identity, &chat, &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
}

async fn stored(store: &HistoryStore, identity: &Identity) -> Vec<Stored> {
    sqlx::query_as(
        "SELECT call_message_id,duration_ms::text,started_at,completed_at,duration_source,
                duration_status,turn_id
         FROM mash.tool_activity WHERE group_id=$1 AND node_id=$2 ORDER BY call_message_id",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_all(&store.pool)
    .await
    .unwrap()
}

fn read(rows: &[ToolCall]) -> Vec<Stored> {
    rows.iter()
        .map(|row| {
            (
                row.call_message_id.clone().unwrap(),
                row.duration_ms.map(|value| value.to_string()),
                row.started_at,
                row.completed_at,
                row.duration_source.map(|source| {
                    match source {
                        DurationSource::Provider => "provider",
                        DurationSource::ExecutionBoundaries => "execution_boundaries",
                        DurationSource::MessageBoundaries => "message_boundaries",
                    }
                    .to_owned()
                }),
                match row.duration_status {
                    DurationStatus::Measured => "measured",
                    DurationStatus::Derived => "derived",
                    DurationStatus::Missing => "missing",
                    DurationStatus::Ambiguous => "ambiguous",
                }
                .to_owned(),
                row.turn_id.clone(),
            )
        })
        .collect()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
#[expect(
    clippy::too_many_lines,
    reason = "one written chat is read back through each path that reports its durations"
)]
async fn postgres_analytics_derived_tool_durations_match_as_written_and_as_read() {
    let (store, identity) = fixture().await;
    write(&store, &identity).await;
    let turn: Option<String> = sqlx::query_scalar(
        "SELECT turn_id FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND id='prompt'",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert!(turn.is_some());
    let text = |value: &str| Some(value.to_owned());
    let expected: Vec<Stored> = vec![
        (
            "derived-call".into(),
            text("3000"),
            Some(2_000),
            Some(5_000),
            text("message_boundaries"),
            "derived".into(),
            turn.clone(),
        ),
        // The recorded runtime stays; only its missing start is the call's time.
        (
            "measured-call".into(),
            text("40"),
            Some(6_000),
            None,
            text("provider"),
            "measured".into(),
            turn.clone(),
        ),
        (
            "undated-call".into(),
            None,
            None,
            None,
            None,
            "missing".into(),
            turn.clone(),
        ),
    ];
    assert_eq!(stored(&store, &identity).await, expected);
    let evidence: Option<String> = sqlx::query_scalar(
        "SELECT duration_message_id FROM mash.tool_activity
         WHERE group_id=$1 AND node_id=$2 AND duration_status='derived'",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(evidence.as_deref(), Some("derived-result"));

    let allowed = [identity.node_id.clone()];
    let mut request = SourceQuery::default();
    let dataset = store
        .analytics_source(&identity, &allowed, &request)
        .await
        .unwrap();
    assert_eq!(read(&dataset.tool_calls), expected);

    // Rows stored before durations were derived read the same without being
    // rewritten. Their turn comes from the next write of the chat.
    sqlx::query(
        "UPDATE mash.tool_activity SET duration_ms=NULL,started_at=NULL,completed_at=NULL,
            duration_source=NULL,duration_message_id=NULL,duration_status='missing',turn_id=NULL
         WHERE group_id=$1 AND node_id=$2 AND duration_status<>'measured'",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .execute(&store.pool)
    .await
    .unwrap();
    let earlier = store
        .analytics_source(&identity, &allowed, &request)
        .await
        .unwrap();
    let mut unturned = expected.clone();
    unturned[0].6 = None;
    unturned[2].6 = None;
    assert_eq!(read(&earlier.tool_calls), unturned);
    assert_eq!(
        earlier.tool_calls[0].duration_message_id.as_deref(),
        Some("derived-result")
    );

    // SQL and the measures built on it keep recorded runtimes apart.
    let counted = store
        .analyze(
            &identity,
            &allowed,
            &query(
                "SELECT duration_status,duration_source,count(*),sum(duration_ms) FROM tool_calls
                 GROUP BY 1,2 ORDER BY 1",
            ),
        )
        .await
        .unwrap();
    let statuses: Vec<_> = counted
        .rows
        .iter()
        .map(|row| (row[0].clone(), row[1].clone()))
        .collect();
    assert_eq!(
        statuses,
        [
            (
                Scalar::Text("derived".into()),
                Scalar::Text("message_boundaries".into())
            ),
            (
                Scalar::Text("measured".into()),
                Scalar::Text("provider".into())
            ),
            (Scalar::Text("missing".into()), Scalar::Null),
        ]
    );

    // A selection that leaves the result out has nothing to measure to.
    request.selection = Some(Selection {
        start: Some(2_000),
        end: Some(4_000),
        ..Selection::default()
    });
    let partial = store
        .analytics_source(&identity, &allowed, &request)
        .await
        .unwrap();
    assert_eq!(partial.tool_calls.len(), 1);
    let row = &partial.tool_calls[0];
    assert_eq!(row.duration_status, DurationStatus::Missing);
    assert_eq!((row.duration_ms, row.started_at), (None, Some(2_000)));
    assert!(row.duration_source.is_none() && row.completed_at.is_none());
    store.retire(&identity).await.unwrap();
}

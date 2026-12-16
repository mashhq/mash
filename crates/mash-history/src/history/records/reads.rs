//! The read signal on a record: how often the group's machines asked for it
//! or were shown it, counted from the usage log in one grouped query. It
//! follows the `memory_reads` analytical view (schema 30): a hook's read is
//! injected, any other is asked, a read from a forgotten chat is not counted,
//! and the dashboard's own lists and lookups are left out of the asked count.
//! Counted for one chat, they are the reads its agent made or was given.
use super::{AppError, PgConnection, database, records};

type Row = (i64, i64, i64, Option<i64>, Option<i64>, Vec<String>);

/// The SQL condition that the usage event `e` is a read made in the chat
/// named by the parameters numbered `chat` and `node`. The read named the
/// chat's ID or its agent's session, and the chat it is told against (as in
/// `memory_reads`: the chat with that ID, else the first with that session)
/// is this one. The dashboard's own reads are none of a chat's, and nothing
/// is told of a forgotten chat.
pub(super) fn in_chat(chat: u8, node: u8) -> String {
    format!(
        "e.node_id=${node} AND e.caller_session IN (${chat},(SELECT c.source_session FROM mash.chats c WHERE c.group_id=e.group_id AND c.node_id=${node} AND c.id=${chat})) AND NOT COALESCE(e.caller IN ('dashboard','desktop'),false) AND (SELECT c.id FROM mash.chats c WHERE c.group_id=e.group_id AND c.node_id=e.node_id AND (c.id=e.caller_session OR c.source_session=e.caller_session) ORDER BY (c.id=e.caller_session) DESC,c.id LIMIT 1)=${chat} AND NOT EXISTS(SELECT 1 FROM mash.tombstones t WHERE t.group_id=e.group_id AND t.node_id=e.node_id AND t.chat_id IN (e.caller_session,${chat}))"
    )
}

/// Agents' asked reads of each `(node, record)` since `since` (Unix ms):
/// how many, and the latest. The session-start index ranks by them.
pub(super) async fn asked(
    connection: &mut PgConnection,
    group: &str,
    keys: &[(&str, &str)],
    since: i64,
) -> Result<Vec<(u64, Option<i64>)>, AppError> {
    let (nodes, ids): (Vec<&str>, Vec<&str>) = keys.iter().copied().unzip();
    let mut found = vec![(0, None); keys.len()];
    for (ordinal, asked, _, last_asked_at, _, _) in
        counted(connection, group, &nodes, &ids, Some(since), None).await?
    {
        if let Some(slot) = usize::try_from(ordinal - 1)
            .ok()
            .and_then(|index| found.get_mut(index))
        {
            *slot = (asked.unsigned_abs(), last_asked_at);
        }
    }
    Ok(found)
}

/// The read counts of each `(nodes[i], ids[i])`, by its ordinal from 1,
/// from the log's reads at or after `since`, else all it holds. With
/// `chat` (its ID and node), only that chat's reads are counted.
async fn counted(
    connection: &mut PgConnection,
    group: &str,
    nodes: &[&str],
    ids: &[&str],
    since: Option<i64>,
    chat: Option<(&str, &str)>,
) -> Result<Vec<Row>, AppError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let sql = format!(
        "SELECT w.ordinal,
                count(*) FILTER (WHERE NOT x.injected AND NOT x.dashboard),
                count(*) FILTER (WHERE x.injected),
                max(e.occurred_at) FILTER (WHERE NOT x.injected AND NOT x.dashboard),
                max(e.occurred_at) FILTER (WHERE x.injected),
                COALESCE(array_agg(DISTINCT x.agent ORDER BY x.agent)
                    FILTER (WHERE NOT x.injected AND NOT x.dashboard AND x.agent IS NOT NULL),
                    '{{}}')
         FROM unnest($2::text[],$3::text[]) WITH ORDINALITY w(node,record,ordinal)
         JOIN mash.usage_events e ON e.group_id=$1
              AND e.results @> jsonb_build_array(jsonb_build_object('node',w.node,'record',w.record))
         CROSS JOIN LATERAL (SELECT
              COALESCE(e.caller='hook',false) OR COALESCE(e.client ~ '^mash-.*-hook$',false) AS injected,
              COALESCE(e.caller IN ('dashboard','desktop'),false) AS dashboard,
              COALESCE((SELECT c.provider FROM mash.chats c
                        WHERE c.group_id=e.group_id AND c.node_id=e.node_id
                          AND (c.id=e.caller_session OR c.source_session=e.caller_session)
                        ORDER BY (c.id=e.caller_session) DESC,c.id LIMIT 1),
                       CASE WHEN e.client NOT LIKE 'mash-%' THEN e.client END) AS agent) x
         WHERE e.outcome='ok' AND e.operation IN ('recall_records','list_records','get_record')
           AND ($4::bigint IS NULL OR e.occurred_at>=$4)
           AND NOT EXISTS (SELECT 1 FROM mash.tombstones t WHERE t.group_id=e.group_id
                             AND t.node_id=e.node_id AND t.chat_id=e.caller_session)
           AND ($5::text IS NULL OR ({in_chat}))
         GROUP BY w.ordinal",
        in_chat = in_chat(5, 6),
    );
    sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(group)
        .bind(nodes)
        .bind(ids)
        .bind(since)
        .bind(chat.map(|(chat, _)| chat))
        .bind(chat.map(|(_, node)| node))
        .fetch_all(connection)
        .await
        .map_err(database)
}

/// Set `reads` on each of `records`, which the caller has just read and so
/// are live. Each is looked up through the log's reference index. With
/// `chat`, only that chat's reads are counted.
pub(super) async fn attach(
    connection: &mut PgConnection,
    group: &str,
    records: &mut [records::Record],
    chat: Option<(&str, &str)>,
) -> Result<(), AppError> {
    if records.is_empty() {
        return Ok(());
    }
    let nodes: Vec<&str> = records
        .iter()
        .map(|record| record.node_id.as_deref().unwrap_or_default())
        .collect();
    let ids: Vec<&str> = records.iter().map(|record| record.id.as_str()).collect();
    let rows = counted(connection, group, &nodes, &ids, None, chat).await?;
    // Counts are of what the log still holds: say since when.
    let since: Option<i64> = sqlx::query_scalar(
        "SELECT occurred_at FROM mash.usage_events WHERE group_id=$1 ORDER BY occurred_at LIMIT 1",
    )
    .bind(group)
    .fetch_optional(connection)
    .await
    .map_err(database)?;
    for record in records.iter_mut() {
        record.reads = Some(records::Reads {
            since,
            ..records::Reads::default()
        });
    }
    for (ordinal, asked, injected, last_asked_at, last_injected_at, agents) in rows {
        let Some(record) = usize::try_from(ordinal - 1)
            .ok()
            .and_then(|index| records.get_mut(index))
        else {
            continue;
        };
        record.reads = Some(records::Reads {
            asked: asked.unsigned_abs(),
            injected: injected.unsigned_abs(),
            last_asked_at,
            last_injected_at,
            agents,
            recording: None,
            since,
        });
    }
    Ok(())
}

WITH failed_calls AS MATERIALIZED (
    SELECT t.id, t.source_id, t.chat_id, t.call_message_id, t.result_message_id,
           t.tool_name, t.program, t.status, t.exit_status, t.duration_ms,
           coalesce(t.completed_at, t.started_at) AS failed_at
      FROM tool_calls t
     WHERE t.chat_id = $chat AND t.pairing_status <> 'ambiguous'
       AND (t.exit_status <> 0 OR t.status IN ('failed', 'error', 'timeout', 'timed_out'))
       AND ($tool = '' OR lower(t.tool_name) = $tool OR lower(t.program) = $tool)
     ORDER BY failed_at ASC NULLS LAST, t.id
     LIMIT 9
), observed_failures AS MATERIALIZED (
    SELECT t.id, 'tool_failure'::text AS kind, t.chat_id, m.node, m.id AS message_id,
           m.created_at AS at, m.role, CASE WHEN $include_output THEN left(m.content, 651) END AS text, t.tool_name AS tool,
           t.program, t.status, t.exit_status, t.duration_ms, t.call_message_id, t.failed_at, m.ordinal
      FROM failed_calls t
     CROSS JOIN LATERAL (
        SELECT id, node, created_at, role, content, ordinal
          FROM messages
         WHERE source_id = t.source_id AND chat_id = t.chat_id
           AND id = coalesce(t.result_message_id, t.call_message_id)
         LIMIT 1
     ) m
), failure_anchor AS MATERIALIZED (
    SELECT ordinal
      FROM observed_failures
     ORDER BY failed_at ASC NULLS LAST, id
     LIMIT 1
), nearby AS MATERIALIZED (
    SELECT 'dialogue'::text AS kind, m.chat_id, m.node, m.id AS message_id,
           m.created_at AS at, m.role, left(m.dialogue_text, 651) AS text, m.ordinal
      FROM messages m
     WHERE m.chat_id = $chat AND m.has_dialogue AND m.role IN ('user', 'assistant')
     ORDER BY abs(m.ordinal - (SELECT ordinal FROM failure_anchor)), m.ordinal DESC, m.id
     LIMIT 8
), failure_items AS (
    SELECT kind, chat_id, node, message_id, at, role, text, tool, program, status,
           exit_status, duration_ms, call_message_id, failed_at, ordinal, id
      FROM observed_failures
    UNION ALL
    SELECT kind, chat_id, node, message_id, at, role, text, NULL::text, NULL::text, NULL::text,
           NULL::integer, NULL::numeric, NULL::text, NULL::timestamptz, ordinal, message_id
      FROM nearby
)
SELECT kind, chat_id, node, message_id, at, role, text, tool, program, status,
       exit_status, duration_ms, call_message_id
  FROM failure_items
 ORDER BY (kind = 'tool_failure') DESC, failed_at ASC NULLS LAST, ordinal, id

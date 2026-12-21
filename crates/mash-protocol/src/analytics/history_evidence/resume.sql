WITH visible AS MATERIALIZED (
    SELECT source_id, chat_id, max(created_at) AS last_seen
      FROM messages
     WHERE has_dialogue AND role IN ('user', 'assistant')
       AND ($chat = '' OR chat_id = $chat)
     GROUP BY source_id, chat_id
), recent AS MATERIALIZED (
    SELECT source_id, chat_id, last_seen
      FROM visible
     ORDER BY last_seen DESC NULLS LAST, source_id, chat_id
     LIMIT 4
), tails AS (
    SELECT r.last_seen, m.source_id, m.chat_id, m.node, m.id AS message_id, m.created_at AS at,
           m.role, left(m.dialogue_text, 1801) AS text,
           CASE WHEN left(m.dialogue_text, 13) = 'Mash handoff:' AND m.role = 'assistant'
                THEN 'handoff' ELSE 'dialogue' END AS kind
      FROM recent r
      CROSS JOIN LATERAL (
          SELECT source_id, chat_id, node, id, created_at, role, dialogue_text
            FROM messages
           WHERE source_id = r.source_id AND chat_id = r.chat_id
             AND has_dialogue AND role IN ('user', 'assistant')
           ORDER BY ordinal DESC, id
           LIMIT 4
      ) m
), handoff AS (
    SELECT m.created_at AS last_seen, m.source_id, m.chat_id, m.node, m.id AS message_id,
           m.created_at AS at, m.role, left(m.dialogue_text, 1801) AS text, 'handoff' AS kind
      FROM messages m
     WHERE m.role = 'assistant' AND m.has_dialogue
       AND ($chat = '' OR m.chat_id = $chat)
       AND left(m.dialogue_text, 13) = 'Mash handoff:'
     ORDER BY m.created_at DESC NULLS LAST, m.source_id, m.id
     LIMIT 1
), resume_items AS (
    SELECT * FROM handoff
    UNION ALL
    SELECT * FROM tails t WHERE NOT EXISTS (
        SELECT 1 FROM handoff h WHERE h.source_id = t.source_id AND h.message_id = t.message_id
    )
    /* recent annotations */
)
SELECT e.kind, e.chat_id, e.node, e.message_id, e.at, e.role, e.text, c.title, c.agent
  FROM resume_items e LEFT JOIN chats c ON c.source_id = e.source_id AND c.id = e.chat_id
 ORDER BY (e.kind = 'handoff') DESC, e.last_seen DESC NULLS LAST, e.source_id, e.chat_id,
          e.at ASC NULLS LAST, e.message_id, e.kind

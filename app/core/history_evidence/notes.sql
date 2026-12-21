    UNION ALL
    SELECT r.last_seen, f.source_id, f.chat_id, m.node, m.id AS message_id, m.created_at AS at,
           m.role, left(f.statement, 651) AS text, f.facet AS kind
      FROM recent r
      CROSS JOIN LATERAL (
          SELECT source_id, chat_id, message_id, statement, facet
            FROM annotation_facts
           WHERE source_id = r.source_id AND chat_id = r.chat_id
             AND latest AND state = 'current' AND facet IN ('choice', 'outcome', 'friction')
           ORDER BY ordinal
           LIMIT 3
      ) f
      JOIN messages m ON m.source_id = f.source_id AND m.chat_id = f.chat_id AND m.id = f.message_id

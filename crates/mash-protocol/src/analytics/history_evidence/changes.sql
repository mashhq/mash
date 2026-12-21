WITH anchor_position AS MATERIALIZED (
    SELECT m.ordinal, m.created_at
      FROM messages m
     WHERE m.node = $node AND m.chat_id = $chat AND m.id = $anchor
       AND (NOT $project OR m.created_at = to_timestamp($anchor_ms / 1000.0))
     LIMIT 1
), relevant AS MATERIALIZED (
    SELECT r.source_id, r.chat_id, r.node, r.message_id, r.kind, r.key, r.repository, r.relation,
           r.node = $node AND r.chat_id = $chat AS same_chat,
           a.ordinal AS anchor_ordinal, a.created_at AS anchor_at
      FROM references r CROSS JOIN anchor_position a
     WHERE ($project OR (r.node = $node AND r.chat_id = $chat))
       AND ($kind = '' OR (r.kind = $kind AND (
           r.key = $key OR (r.kind = 'commit' AND left(r.key, length($key)) = $key)
       )))
), first_observations AS (
    SELECT DISTINCT ON (r.source_id, r.chat_id, r.kind, r.repository, r.key, r.relation)
           r.*, m.created_at AS at, m.ordinal
      FROM relevant r
      CROSS JOIN LATERAL (
          SELECT created_at, ordinal
            FROM messages
           WHERE (source_id, chat_id, id) = (r.source_id, r.chat_id, r.message_id)
             AND ((r.same_chat AND ordinal > r.anchor_ordinal)
                  OR (NOT r.same_chat AND created_at > r.anchor_at))
           LIMIT 1
      ) m
     ORDER BY r.source_id, r.chat_id, r.kind, r.repository, r.key, r.relation, m.ordinal, r.message_id
), answer AS (
    SELECT kind, key, repository, relation, chat_id, node, message_id, at, same_chat, source_id, ordinal
      FROM first_observations
    UNION ALL
    SELECT NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL
     WHERE NOT EXISTS(SELECT 1 FROM anchor_position)
)
SELECT kind, key, repository, relation, chat_id, node, message_id, at, same_chat FROM answer
 ORDER BY at ASC NULLS LAST, source_id, chat_id, ordinal, message_id, kind, key, relation

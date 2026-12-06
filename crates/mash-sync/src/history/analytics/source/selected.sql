, mash_source_messages AS NOT MATERIALIZED (
    SELECT source_id,id,chat_id,turn_id,ordinal,role,
           CASE WHEN $2->'selection'->>'text' IS NULL THEN content
                ELSE coalesce(dialogue_text,content) END AS content,
           CASE WHEN $2->'selection'->>'text' IS NULL THEN dialogue_text END AS dialogue_text,
           (extract(epoch FROM created_at)*1000)::bigint AS created_at,
           model_id,requested_model_id
    FROM mash_query_candidate_messages
    WHERE ($2->'selection'->>'text' IS NULL
           OR ((role='user' OR ($2->'selection'->>'text'='dialogue' AND role='assistant'))
               AND coalesce(dialogue_text,content)<>''))
      AND ($2->'selection'->>'start' IS NULL OR created_at_ms>=($2->'selection'->>'start')::bigint
           OR (created_at_ms IS NULL AND $2->'selection'->>'text' IS NOT NULL))
      AND ($2->'selection'->>'end' IS NULL OR created_at_ms<($2->'selection'->>'end')::bigint
           OR (created_at_ms IS NULL AND $2->'selection'->>'text' IS NOT NULL))
      AND ($2->'selection'->>'start' IS NULL OR partition_key>=($2->'selection'->>'start')::bigint
           OR (partition_key=0 AND created_at_ms IS NULL AND $2->'selection'->>'text' IS NOT NULL))
      AND ($2->'selection'->>'end' IS NULL OR partition_key<($2->'selection'->>'end')::bigint
           OR (partition_key=0 AND created_at_ms IS NULL AND $2->'selection'->>'text' IS NOT NULL))
), mash_source_evidence AS NOT MATERIALIZED (
    SELECT e.* FROM mash_query_data_evidence e JOIN mash_source_messages m
      ON (m.source_id,m.chat_id,m.id)=(e.source_id,e.chat_id,e.message_id)
)

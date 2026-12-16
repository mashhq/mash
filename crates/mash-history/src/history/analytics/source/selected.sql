, mash_source_messages AS NOT MATERIALIZED (
    SELECT source_id,id,chat_id,turn_id,ordinal,role,
           CASE WHEN $2->'selection'->>'text' IS NULL THEN content
                ELSE coalesce(dialogue_text,content) END AS content,
           CASE WHEN $2->'selection'->>'text' IS NULL THEN dialogue_text END AS dialogue_text,
           (extract(epoch FROM created_at)*1000)::bigint AS created_at,
           model_id,requested_model_id,origin
    FROM mash_query_candidate_messages
    -- A text selection is what people and agents said: messages the agent or
    -- another program wrote on the person's side are left out.
    WHERE ($2->'selection'->>'text' IS NULL
           OR ((role='user' OR ($2->'selection'->>'text'='dialogue' AND role='assistant'))
               AND origin='person' AND coalesce(dialogue_text,content)<>''))
      -- One bound per side, on the indexed key (see scope.sql). A dated
      -- message is kept by the range. An undated one has key 0, which keeps
      -- its arm on the same index, and is kept when there is no range or
      -- there is a text selection.
      AND ((created_at_ms IS NOT NULL
            AND ($2->'selection'->>'start' IS NULL OR partition_key>=($2->'selection'->>'start')::bigint)
            AND ($2->'selection'->>'end' IS NULL OR partition_key<($2->'selection'->>'end')::bigint))
           OR (partition_key=0 AND created_at_ms IS NULL
               AND (($2->'selection'->>'start' IS NULL AND $2->'selection'->>'end' IS NULL)
                    OR $2->'selection'->>'text' IS NOT NULL)))
), mash_source_evidence AS MATERIALIZED (
    -- Driven by the few evidence rows, each looking up its own message by
    -- key. Joining the selected messages instead made PostgreSQL build the
    -- text of every selected message, and repeat that for each memory record
    -- it underestimated: one project's selection took over two minutes
    -- instead of a tenth of a second. OFFSET 0 keeps the lookup correlated.
    SELECT e.* FROM mash_query_data_evidence e
    WHERE EXISTS (SELECT 1 FROM mash_source_messages m
                  WHERE (m.source_id,m.chat_id,m.id)=(e.source_id,e.chat_id,e.message_id)
                  OFFSET 0)
)

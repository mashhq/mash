, mash_query_tool_endpoints AS NOT MATERIALIZED (
    -- A stored turn is the call's own or its nearest ancestor's (a result-only
    -- row's is the result's), so it holds only while that endpoint is selected.
    -- A time window can leave that turn out of the selection, where a tool row
    -- has a turn only through a selected endpoint that is a member of one.
    SELECT t.source_id,t.id,t.chat_id,
           CASE WHEN $2->'selection'->>'start' IS NULL AND $2->'selection'->>'end' IS NULL
                     AND (c.id IS NOT NULL OR t.call_message_id IS NULL)
                THEN coalesce(t.turn_id,c.turn_id,r.turn_id)
                ELSE coalesce(c.turn_id,r.turn_id) END AS turn_id,
           t.call_id,CASE WHEN c.id IS NOT NULL THEN t.tool_name END AS tool_name,
           CASE WHEN c.id IS NOT NULL THEN t.tool_kind END AS tool_kind,
           c.id AS call_message_id,r.id AS result_message_id,
           CASE WHEN c.id IS NOT NULL THEN t.call_execution END AS call_execution,
           CASE WHEN r.id IS NOT NULL THEN t.result_execution END AS result_execution,
           CASE WHEN t.pairing_status='ambiguous' THEN 'ambiguous'
                WHEN c.id IS NOT NULL AND r.id IS NOT NULL THEN 'paired'
                WHEN c.id IS NOT NULL THEN 'call_only' ELSE 'result_only' END AS pairing_status,
           CASE WHEN c.created_at_ms>=0 THEN c.created_at_ms END AS called_at_ms,
           -- One provider item carrying both endpoints has no interval between them.
           CASE WHEN r.id<>c.id THEN r.created_at_ms END AS returned_at_ms,
           CASE WHEN c.id IS NOT NULL THEN t.program END AS program,
           CASE WHEN c.id IS NOT NULL THEN t.program_status END AS program_status,
           CASE WHEN r.id IS NOT NULL OR (c.id IS NOT NULL AND t.result_message_id IS NULL)
                THEN t.exit_status END AS exit_status
    FROM mash_analytics_v1.tool_calls t
    LEFT JOIN mash_query_selected_messages c ON (c.group_id,c.node_id,c.id)=(t.group_id,t.node_id,t.call_message_id)
    LEFT JOIN mash_query_selected_messages r ON (r.group_id,r.node_id,r.id)=(t.group_id,t.node_id,t.result_message_id)
    WHERE t.group_id=$1 AND (c.id IS NOT NULL OR r.id IS NOT NULL)
), mash_query_tool_observations AS NOT MATERIALIZED (
    SELECT e.*,
           CASE WHEN result_execution->>'duration_ms' IS NOT NULL THEN result_execution
                WHEN call_execution->>'duration_ms' IS NOT NULL THEN call_execution
                ELSE coalesce(result_execution,call_execution) END AS measurement,
           CASE WHEN result_execution->>'duration_ms' IS NOT NULL THEN result_message_id
                WHEN call_execution->>'duration_ms' IS NOT NULL THEN call_message_id END AS measured_message
    FROM mash_query_tool_endpoints e
), mash_query_tool_measurements AS NOT MATERIALIZED (
    -- What the agent did not record is estimated from message timestamps, as
    -- the write-time derivation does: a start from the calling message when no
    -- execution time was recorded, and a duration to a later result message.
    SELECT o.*,
           measurement->>'started_at_ms' IS NULL AND measurement->>'completed_at_ms' IS NULL
               AND called_at_ms IS NOT NULL AS estimated_start,
           coalesce(measurement->>'started_at_ms' IS NULL AND measurement->>'completed_at_ms' IS NULL
               AND measurement->>'duration_ms' IS NULL AND pairing_status='paired'
               AND returned_at_ms>called_at_ms,false) AS derived
    FROM mash_query_tool_observations o
), mash_query_data_tool_calls AS NOT MATERIALIZED (
    SELECT source_id,id,chat_id,turn_id,call_id,tool_name,tool_kind,call_message_id,result_message_id,
           measurement->>'status' AS status,
           CASE WHEN derived THEN (returned_at_ms-called_at_ms)::numeric(20,0)
                WHEN pairing_status<>'ambiguous' THEN (measurement->>'duration_ms')::numeric(20,0) END AS duration_ms,
           to_timestamp(CASE WHEN estimated_start THEN called_at_ms
                             ELSE (measurement->>'started_at_ms')::bigint END::double precision / 1000) AS started_at,
           to_timestamp(CASE WHEN derived THEN returned_at_ms
                             ELSE (measurement->>'completed_at_ms')::bigint END::double precision / 1000) AS completed_at,
           CASE WHEN derived THEN 'message_boundaries'
                WHEN pairing_status<>'ambiguous' THEN measurement->>'duration_source' END AS duration_source,
           CASE WHEN derived THEN result_message_id
                WHEN pairing_status<>'ambiguous' THEN measured_message END AS duration_message_id,
           pairing_status,
           CASE WHEN pairing_status='ambiguous' THEN 'ambiguous'
                WHEN measurement->>'duration_ms' IS NOT NULL THEN 'measured'
                WHEN derived THEN 'derived' ELSE 'missing' END AS duration_status,
           program,program_status,exit_status
    FROM mash_query_tool_measurements
)

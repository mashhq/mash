, mash_query_tool_endpoints AS (
    SELECT t.source_id,t.id,t.chat_id,coalesce(c.turn_id,r.turn_id) AS turn_id,
           t.call_id,CASE WHEN c.id IS NOT NULL THEN t.tool_name END AS tool_name,
           CASE WHEN c.id IS NOT NULL THEN t.tool_kind END AS tool_kind,
           c.id AS call_message_id,r.id AS result_message_id,
           CASE WHEN c.id IS NOT NULL THEN t.call_execution END AS call_execution,
           CASE WHEN r.id IS NOT NULL THEN t.result_execution END AS result_execution,
           CASE WHEN t.pairing_status='ambiguous' THEN 'ambiguous'
                WHEN c.id IS NOT NULL AND r.id IS NOT NULL THEN 'paired'
                WHEN c.id IS NOT NULL THEN 'call_only' ELSE 'result_only' END AS pairing_status
    FROM mash_analytics_v1.tool_calls t JOIN mash_query_nodes n USING(group_id,node_id)
    LEFT JOIN mash_query_data_messages c ON (c.source_id,c.id)=(t.source_id,t.call_message_id)
    LEFT JOIN mash_query_data_messages r ON (r.source_id,r.id)=(t.source_id,t.result_message_id)
    WHERE c.id IS NOT NULL OR r.id IS NOT NULL
), mash_query_tool_measurements AS (
    SELECT e.*,
           CASE WHEN result_execution->>'duration_ms' IS NOT NULL THEN result_execution
                WHEN call_execution->>'duration_ms' IS NOT NULL THEN call_execution
                ELSE coalesce(result_execution,call_execution) END AS measurement,
           CASE WHEN result_execution->>'duration_ms' IS NOT NULL THEN result_message_id
                WHEN call_execution->>'duration_ms' IS NOT NULL THEN call_message_id END AS measured_message
    FROM mash_query_tool_endpoints e
), mash_query_data_tool_calls AS (
    SELECT source_id,id,chat_id,turn_id,call_id,tool_name,tool_kind,call_message_id,result_message_id,
           measurement->>'status' AS status,
           CASE WHEN pairing_status<>'ambiguous' THEN (measurement->>'duration_ms')::numeric(20,0) END AS duration_ms,
           to_timestamp((measurement->>'started_at_ms')::double precision / 1000) AS started_at,
           to_timestamp((measurement->>'completed_at_ms')::double precision / 1000) AS completed_at,
           CASE WHEN pairing_status<>'ambiguous' THEN measurement->>'duration_source' END AS duration_source,
           CASE WHEN pairing_status<>'ambiguous' THEN measured_message END AS duration_message_id,
           pairing_status,
           CASE WHEN pairing_status='ambiguous' THEN 'ambiguous'
                WHEN measurement->>'duration_ms' IS NOT NULL THEN 'measured' ELSE 'missing' END AS duration_status
    FROM mash_query_tool_measurements
)

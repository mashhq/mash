, mash_query_tool_selected AS NOT MATERIALIZED (
    -- A row carries its endpoint messages' timestamp and turn, stored with it
    -- in its chat's transaction, and those messages are in its own chat. So an
    -- endpoint is selected exactly when its message is: the chat is a candidate
    -- and the message's time and turn pass the selection. An undated message
    -- is outside any time window. No message is read here.
    SELECT t.*,
           t.call_message_id IS NOT NULL
             AND coalesce(($2->'selection'->>'start' IS NULL OR t.call_created_at>=($2->'selection'->>'start')::bigint)
                      AND ($2->'selection'->>'end' IS NULL OR t.call_created_at<($2->'selection'->>'end')::bigint),false)
             AND ($2->'selection'->'turns' IS NULL OR $2->'selection'->'turns'='null'::jsonb
                  OR EXISTS (SELECT 1 FROM jsonb_array_elements($2->'selection'->'turns') ref
                             WHERE ref->>'source_id'=t.source_id AND ref->>'chat_id'=t.chat_id
                               AND ref->>'turn_id'=t.call_turn_id)) AS called,
           t.result_message_id IS NOT NULL
             AND coalesce(($2->'selection'->>'start' IS NULL OR t.result_created_at>=($2->'selection'->>'start')::bigint)
                      AND ($2->'selection'->>'end' IS NULL OR t.result_created_at<($2->'selection'->>'end')::bigint),false)
             AND ($2->'selection'->'turns' IS NULL OR $2->'selection'->'turns'='null'::jsonb
                  OR EXISTS (SELECT 1 FROM jsonb_array_elements($2->'selection'->'turns') ref
                             WHERE ref->>'source_id'=t.source_id AND ref->>'chat_id'=t.chat_id
                               AND ref->>'turn_id'=t.result_turn_id)) AS returned
    FROM mash_analytics_v1.tool_calls t
    WHERE t.group_id=$1 AND EXISTS (SELECT 1 FROM mash_query_candidate_chats c
                  WHERE (c.group_id,c.node_id,c.id)=(t.group_id,t.node_id,t.chat_id))
), mash_query_tool_endpoints AS NOT MATERIALIZED (
    -- A stored turn is the call's own or its nearest ancestor's (a result-only
    -- row's is the result's), so it holds only while that endpoint is selected.
    -- A time window can leave that turn out of the selection, where a tool row
    -- has a turn only through a selected endpoint that is a member of one.
    SELECT t.source_id,t.id,t.chat_id,
           CASE WHEN $2->'selection'->>'start' IS NULL AND $2->'selection'->>'end' IS NULL
                     AND (t.called OR t.call_message_id IS NULL)
                THEN coalesce(t.turn_id,CASE WHEN t.called THEN t.call_turn_id END,
                              CASE WHEN t.returned THEN t.result_turn_id END)
                ELSE coalesce(CASE WHEN t.called THEN t.call_turn_id END,
                              CASE WHEN t.returned THEN t.result_turn_id END) END AS turn_id,
           -- A row stored without a call was named by its result, as Codex names
           -- a function output; otherwise the name belongs to the call.
           t.call_id,CASE WHEN t.called OR t.call_message_id IS NULL THEN t.tool_name END AS tool_name,
           CASE WHEN t.called THEN t.tool_kind END AS tool_kind,
           CASE WHEN t.called THEN t.call_message_id END AS call_message_id,
           CASE WHEN t.returned THEN t.result_message_id END AS result_message_id,
           CASE WHEN t.called THEN t.call_execution END AS call_execution,
           CASE WHEN t.returned THEN t.result_execution END AS result_execution,
           CASE WHEN t.pairing_status='ambiguous' THEN 'ambiguous'
                WHEN t.called AND t.returned THEN 'paired'
                WHEN t.called THEN 'call_only' ELSE 'result_only' END AS pairing_status,
           CASE WHEN t.called AND t.call_created_at>=0 THEN t.call_created_at END AS called_at_ms,
           -- One provider item carrying both endpoints has no interval between them.
           CASE WHEN t.called AND t.returned AND t.result_message_id<>t.call_message_id
                THEN t.result_created_at END AS returned_at_ms,
           -- Each recorded field is read from its endpoint once, here.
           CASE WHEN t.called THEN t.call_execution->>'duration_ms' END AS call_duration,
           CASE WHEN t.called THEN t.call_execution->>'started_at_ms' END AS call_started,
           CASE WHEN t.called THEN t.call_execution->>'completed_at_ms' END AS call_completed,
           CASE WHEN t.called THEN t.call_execution->>'status' END AS call_status,
           CASE WHEN t.called THEN t.call_execution->>'duration_source' END AS call_source,
           CASE WHEN t.returned THEN t.result_execution->>'duration_ms' END AS result_duration,
           CASE WHEN t.returned THEN t.result_execution->>'started_at_ms' END AS result_started,
           CASE WHEN t.returned THEN t.result_execution->>'completed_at_ms' END AS result_completed,
           CASE WHEN t.returned THEN t.result_execution->>'status' END AS result_status,
           CASE WHEN t.returned THEN t.result_execution->>'duration_source' END AS result_source,
           t.returned AND t.result_execution IS NOT NULL AS result_recorded,
           -- The program belongs to the call; the exit status to the result,
           -- or to a call recorded with none.
           CASE WHEN t.called THEN t.program END AS program,
           CASE WHEN t.called THEN t.program_status END AS program_status,
           CASE WHEN t.returned OR (t.called AND t.result_message_id IS NULL)
                THEN t.exit_status END AS exit_status
    FROM mash_query_tool_selected t
    WHERE t.called OR t.returned
    -- Keep the fields above computed once for each row, and the rows that are
    -- sorted and grouped free of the stored endpoint documents.
    OFFSET 0
), mash_query_tool_observations AS NOT MATERIALIZED (
    -- One whole observation: a result with a duration, a call with one, else
    -- the result's record, else the call's.
    SELECT e.*,
           CASE WHEN result_duration IS NOT NULL THEN result_message_id
                WHEN call_duration IS NOT NULL THEN call_message_id END AS measured_message,
           CASE WHEN result_duration IS NOT NULL OR (call_duration IS NULL AND result_recorded)
                THEN result_duration ELSE call_duration END AS recorded_duration,
           CASE WHEN result_duration IS NOT NULL OR (call_duration IS NULL AND result_recorded)
                THEN result_started ELSE call_started END AS recorded_started,
           CASE WHEN result_duration IS NOT NULL OR (call_duration IS NULL AND result_recorded)
                THEN result_completed ELSE call_completed END AS recorded_completed,
           CASE WHEN result_duration IS NOT NULL OR (call_duration IS NULL AND result_recorded)
                THEN result_status ELSE call_status END AS recorded_status,
           CASE WHEN result_duration IS NOT NULL OR (call_duration IS NULL AND result_recorded)
                THEN result_source ELSE call_source END AS recorded_source
    FROM mash_query_tool_endpoints e
), mash_query_tool_measurements AS NOT MATERIALIZED (
    -- What the agent did not record is estimated from message timestamps, as
    -- the write-time derivation does: a start from the calling message when no
    -- execution time was recorded, and a duration to a later result message.
    SELECT o.*,
           recorded_started IS NULL AND recorded_completed IS NULL
               AND called_at_ms IS NOT NULL AS estimated_start,
           coalesce(recorded_started IS NULL AND recorded_completed IS NULL
               AND recorded_duration IS NULL AND pairing_status='paired'
               AND returned_at_ms>called_at_ms,false) AS derived
    FROM mash_query_tool_observations o
), mash_query_data_tool_calls AS NOT MATERIALIZED (
    SELECT source_id,id,chat_id,turn_id,call_id,tool_name,tool_kind,call_message_id,result_message_id,
           recorded_status AS status,
           CASE WHEN derived THEN (returned_at_ms-called_at_ms)::numeric(20,0)
                WHEN pairing_status<>'ambiguous' THEN recorded_duration::numeric(20,0) END AS duration_ms,
           to_timestamp(CASE WHEN estimated_start THEN called_at_ms
                             ELSE recorded_started::bigint END::double precision / 1000) AS started_at,
           to_timestamp(CASE WHEN derived THEN returned_at_ms
                             ELSE recorded_completed::bigint END::double precision / 1000) AS completed_at,
           CASE WHEN derived THEN 'message_boundaries'
                WHEN pairing_status<>'ambiguous' THEN recorded_source END AS duration_source,
           CASE WHEN derived THEN result_message_id
                WHEN pairing_status<>'ambiguous' THEN measured_message END AS duration_message_id,
           pairing_status,
           CASE WHEN pairing_status='ambiguous' THEN 'ambiguous'
                WHEN recorded_duration IS NOT NULL THEN 'measured'
                WHEN derived THEN 'derived' ELSE 'missing' END AS duration_status,
           program,program_status,exit_status,
           -- Classify the selected observation, after excluding hidden endpoints.
           CASE WHEN pairing_status='ambiguous' THEN NULL
                WHEN exit_status<>0 OR recorded_status IN ('failed','error','timeout','timed_out') THEN 'failed'
                WHEN exit_status=0 OR recorded_status IN ('success','succeeded','ok','completed') THEN 'succeeded'
                WHEN recorded_status IN ('cancelled','canceled') THEN 'cancelled'
           END AS outcome
    FROM mash_query_tool_measurements
)

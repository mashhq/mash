-- Authorization is admitted once for each SQL statement. The reader's
-- protected repeatable-read context remains fixed, while statement time
-- advances between commands. Request and statement timeouts bound execution.
-- STABLE permits the planner to prune unused history text and push selections
-- through the service's read-only CTEs without weakening view privileges.
CREATE OR REPLACE FUNCTION mash_analytics_v1.authorized_scope()
RETURNS TABLE(group_id text,nodes text[])
LANGUAGE sql STABLE SECURITY DEFINER
SET search_path=pg_catalog,pg_temp ROWS 1
AS $$
    SELECT c.group_id,c.nodes
    FROM mash.analytics_context c
    JOIN pg_catalog.pg_stat_activity a
      ON a.pid=c.backend_pid AND a.backend_start=c.backend_start
         AND a.xact_start=c.transaction_start
    WHERE a.pid=pg_catalog.pg_backend_pid()
      AND a.datname=pg_catalog.current_database()
      AND a.usename='mash_analytics_reader'
      AND session_user='mash_analytics_reader'
      AND c.expires_at>pg_catalog.statement_timestamp()
$$;

-- Chat replacements rewrite their messages in the same transaction. Keep the
-- inherited warning flag on each message so bounded warning checks can use a
-- narrow partial index without reading canonical or displayed history text.
UPDATE mash.messages m SET analytical_nul=true
FROM mash.chats c
WHERE (c.group_id,c.node_id,c.id)=(m.group_id,m.node_id,m.chat_id)
  AND c.analytical_nul AND NOT m.analytical_nul;
CREATE INDEX messages_analytical_nul
ON mash.messages(group_id,node_id,chat_id,created_at) WHERE analytical_nul;
CREATE INDEX messages_undated
ON mash.messages(group_id,node_id,chat_id) WHERE created_at IS NULL;
CREATE INDEX messages_chat_role_time
ON mash.messages(group_id,node_id,chat_id,role,created_at);

CREATE OR REPLACE VIEW mash_analytics_v1.chats WITH (security_barrier=true) AS
SELECT c.group_id,c.node_id,m.instance AS source_id,c.id,c.provider AS agent,
       c.display_title AS title,c.display_project AS project,c.display_repository AS repository,
       to_timestamp(c.created_at::double precision / 1000) AS started_at,
       to_timestamp(c.updated_at::double precision / 1000) AS updated_at,
       c.subagent IS NOT NULL AS is_subagent,c.analytical_nul
FROM mash.chats c JOIN mash.machines m USING(group_id,node_id)
WHERE c.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND c.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                  WHERE (t.group_id,t.node_id,t.chat_id)=(c.group_id,c.node_id,c.id));

CREATE OR REPLACE VIEW mash_analytics_v1.messages WITH (security_barrier=true) AS
SELECT m.group_id,m.node_id,machine.instance AS source_id,m.id,m.chat_id,m.turn_id,m.ordinal,m.role,
       m.display_content AS content,m.display_projection AS dialogue_text,
       to_timestamp(m.created_at::double precision / 1000) AS created_at,
       m.display_tools->'model'->>'observed' AS model_id,
       m.display_tools->'model'->>'requested' AS requested_model_id,
       m.created_at AS created_at_ms,m.analytical_nul
FROM mash.messages m JOIN mash.machines machine USING(group_id,node_id)
WHERE m.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND m.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                  WHERE (t.group_id,t.node_id,t.chat_id)=(m.group_id,m.node_id,m.chat_id));

CREATE OR REPLACE VIEW mash_analytics_v1.turns WITH (security_barrier=true) AS
SELECT t.group_id,t.node_id,machine.instance AS source_id,t.id,t.chat_id,t.revision,t.boundary,t.closed,
       to_timestamp(t.created_at::double precision / 1000) AS created_at,
       to_timestamp(t.updated_at::double precision / 1000) AS updated_at
FROM mash.turns t JOIN mash.machines machine USING(group_id,node_id)
WHERE t.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND t.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones forgotten
                  WHERE (forgotten.group_id,forgotten.node_id,forgotten.chat_id)=(t.group_id,t.node_id,t.chat_id));

CREATE OR REPLACE VIEW mash_analytics_v1.tool_calls WITH (security_barrier=true) AS
SELECT t.group_id,t.node_id,machine.instance AS source_id,t.id,t.chat_id,t.turn_id,t.call_id,
       t.tool_name,t.tool_kind,t.call_message_id,t.result_message_id,t.status,
       t.duration_ms,to_timestamp(t.started_at::double precision / 1000) AS started_at,
       to_timestamp(t.completed_at::double precision / 1000) AS completed_at,
       t.duration_source,t.duration_message_id,t.pairing_status,t.duration_status,
       t.call_execution,t.result_execution
FROM mash.tool_activity t JOIN mash.machines machine USING(group_id,node_id)
WHERE t.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND t.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones forgotten
                  WHERE (forgotten.group_id,forgotten.node_id,forgotten.chat_id)=(t.group_id,t.node_id,t.chat_id));

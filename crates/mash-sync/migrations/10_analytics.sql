-- Logical contracts evolve independently from the canonical storage schema.
-- Service-owned CTEs apply authorization and expose only the public columns.
CREATE SCHEMA mash_analytics_v1;

CREATE VIEW mash_analytics_v1.chats AS
SELECT c.group_id,c.node_id,s.instance AS source_id,c.id,c.provider AS agent,
       c.display_title AS title,c.display_project AS project,c.display_repository AS repository,
       to_timestamp(c.created_at::double precision / 1000) AS started_at,
       to_timestamp(c.updated_at::double precision / 1000) AS updated_at,
       c.subagent IS NOT NULL AS is_subagent
FROM mash.chats c JOIN mash.machines s USING(group_id,node_id)
WHERE NOT EXISTS (SELECT 1 FROM mash.tombstones t
                  WHERE (t.group_id,t.node_id,t.chat_id)=(c.group_id,c.node_id,c.id));

CREATE VIEW mash_analytics_v1.messages AS
SELECT m.group_id,m.node_id,c.source_id,m.id,m.chat_id,m.turn_id,m.ordinal,m.role,
       m.display_content AS content,m.display_projection AS dialogue_text,
       to_timestamp(m.created_at::double precision / 1000) AS created_at,
       m.display_tools->'model'->>'observed' AS model_id,
       m.display_tools->'model'->>'requested' AS requested_model_id,
       m.created_at AS created_at_ms
FROM mash.messages m JOIN mash_analytics_v1.chats c
  ON (c.group_id,c.node_id,c.id)=(m.group_id,m.node_id,m.chat_id);

CREATE VIEW mash_analytics_v1.turns AS
SELECT t.group_id,t.node_id,c.source_id,t.id,t.chat_id,t.revision,t.boundary,t.closed,
       to_timestamp(t.created_at::double precision / 1000) AS created_at,
       to_timestamp(t.updated_at::double precision / 1000) AS updated_at
FROM mash.turns t JOIN mash_analytics_v1.chats c
  ON (c.group_id,c.node_id,c.id)=(t.group_id,t.node_id,t.chat_id);

CREATE VIEW mash_analytics_v1.tool_calls AS
SELECT t.group_id,t.node_id,c.source_id,t.id,t.chat_id,t.turn_id,t.call_id,
       t.tool_name,t.tool_kind,t.call_message_id,t.result_message_id,t.status,
       t.duration_ms,to_timestamp(t.started_at::double precision / 1000) AS started_at,
       to_timestamp(t.completed_at::double precision / 1000) AS completed_at,
       t.duration_source,t.duration_message_id,t.pairing_status,t.duration_status,
       t.call_execution,t.result_execution
FROM mash.tool_activity t JOIN mash_analytics_v1.chats c
  ON (c.group_id,c.node_id,c.id)=(t.group_id,t.node_id,t.chat_id);

CREATE VIEW mash_analytics_v1.memories AS
SELECT r.group_id,r.node_id,s.instance AS source_id,r.id,r.kind,
       r.display_scope AS scope,r.revision,v.display_body->>'statement' AS body,
       to_timestamp(v.recorded_at::double precision / 1000) AS recorded_at
FROM mash.records r JOIN mash.machines s USING(group_id,node_id)
JOIN mash.record_revisions v
  ON (v.group_id,v.node_id,v.record_id,v.revision)=(r.group_id,r.node_id,r.id,r.revision)
WHERE NOT r.forgotten AND NOT EXISTS (
    SELECT 1 FROM mash.record_evidence e
    LEFT JOIN mash.messages m
      ON (m.group_id,m.node_id,m.chat_id,m.id)=(e.group_id,e.node_id,e.chat_id,e.message_id)
    WHERE (e.group_id,e.node_id,e.record_id,e.revision)=(r.group_id,r.node_id,r.id,r.revision)
      AND (m.id IS NULL OR m.content_fingerprint<>e.fingerprint
           OR strpos(m.content,e.quote)=0
           OR (e.source_role IS NOT NULL AND m.role<>e.source_role)
           OR EXISTS (SELECT 1 FROM mash.tombstones t
                      WHERE (t.group_id,t.node_id,t.chat_id)=(e.group_id,e.node_id,e.chat_id)))
);

CREATE VIEW mash_analytics_v1.evidence AS
SELECT e.group_id,e.node_id,r.source_id,e.record_id,e.revision,
       e.chat_id,e.message_id,e.display_quote AS quote
FROM mash.record_evidence e JOIN mash_analytics_v1.memories r
  ON (r.group_id,r.node_id,r.id,r.revision)=(e.group_id,e.node_id,e.record_id,e.revision);

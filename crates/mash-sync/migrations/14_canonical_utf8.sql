-- PostgreSQL text and JSONB reject NUL, which can occur in real tool output.
-- Canonical UTF-8 bytes and opaque JSON preserve the full original value.
DROP VIEW mash_analytics_v1.evidence;
DROP VIEW mash_analytics_v1.memories;
DROP VIEW mash_analytics_v1.messages;
DROP VIEW mash_analytics_v1.turns;
DROP VIEW mash_analytics_v1.tool_calls;
DROP VIEW mash_analytics_v1.chats;
ALTER TABLE mash.chats ADD COLUMN parent_chat_id text;
UPDATE mash.chats SET parent_chat_id=subagent->>'parent_chat_id';
ALTER TABLE mash.source_messages ADD COLUMN attachment_digests text[] NOT NULL DEFAULT '{}';
ALTER TABLE mash.ingestion_messages ADD COLUMN attachment_digests text[] NOT NULL DEFAULT '{}';
UPDATE mash.source_messages SET attachment_digests=ARRAY(
    SELECT item#>>'{metadata,digest}' FROM jsonb_array_elements(message->'attachments') item
    WHERE item#>>'{metadata,digest}' IS NOT NULL
);
UPDATE mash.ingestion_messages SET attachment_digests=ARRAY(
    SELECT item#>>'{metadata,digest}' FROM jsonb_array_elements(message->'attachments') item
    WHERE item#>>'{metadata,digest}' IS NOT NULL
);
ALTER TABLE mash.messages
    ALTER COLUMN content TYPE bytea USING convert_to(content,'UTF8'),
    ALTER COLUMN projection TYPE bytea USING convert_to(projection,'UTF8'),
    ALTER COLUMN tools TYPE json USING tools::json,
    ALTER COLUMN attachments TYPE json USING attachments::json;
ALTER TABLE mash.ingestion_messages ALTER COLUMN message TYPE json USING message::json;
ALTER TABLE mash.source_messages ALTER COLUMN message TYPE json USING message::json;
-- Raw JSON text extraction rejects NUL even in unrelated fields. The typed
-- BeginSource writer binds chat_id and metadata.id from the same Chat value.
ALTER TABLE mash.ingestion_attempts DROP CONSTRAINT ingestion_attempts_check;
ALTER TABLE mash.ingestion_attempts ALTER COLUMN metadata TYPE json USING metadata::json;
ALTER TABLE mash.source_contributions ALTER COLUMN metadata TYPE json USING metadata::json;
ALTER TABLE mash.messages ADD COLUMN analytical_nul boolean NOT NULL DEFAULT false;
ALTER TABLE mash.chats ADD COLUMN analytical_nul boolean NOT NULL DEFAULT false;
ALTER TABLE mash.chats
    ALTER COLUMN title TYPE bytea USING convert_to(title,'UTF8'),
    ALTER COLUMN project TYPE bytea USING convert_to(project,'UTF8'),
    ALTER COLUMN repository TYPE bytea USING convert_to(repository,'UTF8'),
    ALTER COLUMN enrichment TYPE json USING enrichment::json,
    ALTER COLUMN subagent TYPE json USING subagent::json;

CREATE VIEW mash_analytics_v1.chats WITH (security_barrier=true) AS
SELECT c.group_id,c.node_id,m.instance AS source_id,c.id,c.provider AS agent,
       c.display_title AS title,c.display_project AS project,c.display_repository AS repository,
       to_timestamp(c.created_at::double precision / 1000) AS started_at,
       to_timestamp(c.updated_at::double precision / 1000) AS updated_at,
       c.subagent IS NOT NULL AS is_subagent,c.analytical_nul
FROM mash.chats c JOIN mash.machines m USING(group_id,node_id)
CROSS JOIN mash_analytics_v1.authorized_scope() s
WHERE c.group_id=s.group_id AND c.node_id=ANY(s.nodes)
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                  WHERE (t.group_id,t.node_id,t.chat_id)=(c.group_id,c.node_id,c.id));

CREATE VIEW mash_analytics_v1.messages WITH (security_barrier=true) AS
SELECT m.group_id,m.node_id,c.source_id,m.id,m.chat_id,m.turn_id,m.ordinal,m.role,
       m.display_content AS content,m.display_projection AS dialogue_text,
       to_timestamp(m.created_at::double precision / 1000) AS created_at,
       m.display_tools->'model'->>'observed' AS model_id,
       m.display_tools->'model'->>'requested' AS requested_model_id,
       m.created_at AS created_at_ms,(m.analytical_nul OR c.analytical_nul) AS analytical_nul
FROM mash.messages m JOIN mash_analytics_v1.chats c
  ON (c.group_id,c.node_id,c.id)=(m.group_id,m.node_id,m.chat_id);

CREATE VIEW mash_analytics_v1.turns WITH (security_barrier=true) AS
SELECT t.group_id,t.node_id,c.source_id,t.id,t.chat_id,t.revision,t.boundary,t.closed,
       to_timestamp(t.created_at::double precision / 1000) AS created_at,
       to_timestamp(t.updated_at::double precision / 1000) AS updated_at
FROM mash.turns t JOIN mash_analytics_v1.chats c
  ON (c.group_id,c.node_id,c.id)=(t.group_id,t.node_id,t.chat_id);

CREATE VIEW mash_analytics_v1.tool_calls WITH (security_barrier=true) AS
SELECT t.group_id,t.node_id,c.source_id,t.id,t.chat_id,t.turn_id,t.call_id,
       t.tool_name,t.tool_kind,t.call_message_id,t.result_message_id,t.status,
       t.duration_ms,to_timestamp(t.started_at::double precision / 1000) AS started_at,
       to_timestamp(t.completed_at::double precision / 1000) AS completed_at,
       t.duration_source,t.duration_message_id,t.pairing_status,t.duration_status,
       t.call_execution,t.result_execution
FROM mash.tool_activity t JOIN mash_analytics_v1.chats c
  ON (c.group_id,c.node_id,c.id)=(t.group_id,t.node_id,t.chat_id);

CREATE VIEW mash_analytics_v1.memories WITH (security_barrier=true) AS
SELECT r.group_id,r.node_id,machine.instance AS source_id,r.id,r.kind,
       r.display_scope AS scope,r.revision,v.display_body->>'statement' AS body,
       to_timestamp(v.recorded_at::double precision / 1000) AS recorded_at
FROM mash.records r JOIN mash.machines machine USING(group_id,node_id)
JOIN mash.record_revisions v
  ON (v.group_id,v.node_id,v.record_id,v.revision)=(r.group_id,r.node_id,r.id,r.revision)
CROSS JOIN mash_analytics_v1.authorized_scope() s
WHERE r.group_id=s.group_id AND r.node_id=ANY(s.nodes)
  AND NOT r.forgotten AND NOT EXISTS (
    SELECT 1 FROM mash.record_evidence e
    LEFT JOIN mash.messages m
      ON (m.group_id,m.node_id,m.chat_id,m.id)=(e.group_id,e.node_id,e.chat_id,e.message_id)
    WHERE (e.group_id,e.node_id,e.record_id,e.revision)=(r.group_id,r.node_id,r.id,r.revision)
      AND (m.id IS NULL OR m.content_fingerprint<>e.fingerprint
           OR position(convert_to(e.quote,'UTF8') IN m.content)=0
           OR (e.source_role IS NOT NULL AND m.role<>e.source_role)
           OR EXISTS (SELECT 1 FROM mash.tombstones t
                      WHERE (t.group_id,t.node_id,t.chat_id)=(e.group_id,e.node_id,e.chat_id)))
);
CREATE VIEW mash_analytics_v1.evidence WITH (security_barrier=true) AS
SELECT e.group_id,e.node_id,r.source_id,e.record_id,e.revision,
       e.chat_id,e.message_id,e.display_quote AS quote
FROM mash.record_evidence e JOIN mash_analytics_v1.memories r
  ON (r.group_id,r.node_id,r.id,r.revision)=(e.group_id,e.node_id,e.record_id,e.revision);
GRANT SELECT ON ALL TABLES IN SCHEMA mash_analytics_v1 TO mash_analytics_reader;

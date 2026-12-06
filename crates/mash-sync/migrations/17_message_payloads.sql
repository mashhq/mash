-- Keep frequently aggregated metadata physically separate from transcript and
-- opaque tool bytes. Retaining the original payload heap avoids a second copy
-- of the largest data during migration. The new metadata heap is compact from
-- its first read, without requiring a later VACUUM FULL or CLUSTER.
LOCK TABLE mash.messages IN ACCESS EXCLUSIVE MODE;
CREATE TABLE mash.message_metadata (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL CHECK (id<>''),
    chat_id text NOT NULL,
    ordinal bigint NOT NULL CHECK (ordinal>=0),
    role text NOT NULL,
    context_parent text CHECK (context_parent IS NULL OR context_parent<>id),
    turn_id text,
    created_at bigint,
    content_fingerprint text NOT NULL DEFAULT '',
    analytical_nul boolean NOT NULL DEFAULT false,
    model_id text,
    requested_model_id text,
    dialogue_characters bigint NOT NULL CHECK (dialogue_characters>=0),
    has_dialogue boolean NOT NULL,
    projection_present boolean NOT NULL,
    PRIMARY KEY (group_id,node_id,id),
    UNIQUE (group_id,node_id,chat_id,ordinal),
    FOREIGN KEY (group_id,node_id,chat_id) REFERENCES mash.chats ON DELETE CASCADE,
    FOREIGN KEY (group_id,node_id,chat_id,turn_id)
        REFERENCES mash.turns(group_id,node_id,chat_id,id) DEFERRABLE INITIALLY DEFERRED
);
INSERT INTO mash.message_metadata
SELECT group_id,node_id,id,chat_id,ordinal,role,context_parent,turn_id,created_at,
       content_fingerprint,analytical_nul,display_tools->'model'->>'observed',
       display_tools->'model'->>'requested',char_length(display_projection),
       btrim(display_projection)<>'',octet_length(projection)>0
FROM mash.messages;
-- Resolve the copied turn references before PostgreSQL builds indexes on this
-- populated table. Its deferred FK otherwise leaves pending trigger events.
SET CONSTRAINTS ALL IMMEDIATE;

DROP VIEW mash_analytics_v1.evidence;
DROP VIEW mash_analytics_v1.memories;
DROP VIEW mash_analytics_v1.messages;
ALTER TABLE mash.messages RENAME TO message_payloads;
ALTER TABLE mash.message_payloads RENAME CONSTRAINT messages_pkey TO message_payloads_pkey;
ALTER TABLE mash.message_payloads
    DROP COLUMN chat_id,
    DROP COLUMN ordinal,
    DROP COLUMN role,
    DROP COLUMN context_parent,
    DROP COLUMN turn_id,
    DROP COLUMN created_at,
    DROP COLUMN content_fingerprint,
    DROP COLUMN analytical_nul;
ALTER TABLE mash.message_metadata RENAME TO messages;
ALTER TABLE mash.messages RENAME CONSTRAINT message_metadata_pkey TO messages_pkey;
ALTER TABLE mash.message_payloads ADD FOREIGN KEY (group_id,node_id,id)
    REFERENCES mash.messages ON DELETE CASCADE;
CREATE INDEX messages_time ON mash.messages(group_id,created_at,node_id) WHERE created_at IS NOT NULL;
CREATE INDEX messages_turn ON mash.messages(group_id,node_id,turn_id) WHERE turn_id IS NOT NULL;
CREATE INDEX messages_analytical_nul ON mash.messages(group_id,node_id,chat_id,created_at) WHERE analytical_nul;
CREATE INDEX messages_undated ON mash.messages(group_id,node_id,chat_id) WHERE created_at IS NULL;
CREATE INDEX messages_chat_role_time ON mash.messages(group_id,node_id,chat_id,role,created_at);

-- Canonical readers decode required payload columns. A missing payload fails
-- decoding instead of silently omitting a message. The sole canonical writer
-- inserts both rows in one statement inside the history transaction.
CREATE VIEW mash.message_details AS
SELECT m.*,p.content,p.projection,p.tools,p.attachments,p.display_content,
       p.display_projection,p.display_tools,p.display_attachments
FROM mash.messages m LEFT JOIN mash.message_payloads p USING(group_id,node_id,id);

CREATE VIEW mash_analytics_v1.messages WITH (security_barrier=true) AS
SELECT m.group_id,m.node_id,machine.instance AS source_id,m.id,m.chat_id,m.turn_id,m.ordinal,m.role,
       p.display_content AS content,p.display_projection AS dialogue_text,
       to_timestamp(m.created_at::double precision / 1000) AS created_at,
       m.model_id,m.requested_model_id,m.created_at AS created_at_ms,m.analytical_nul,
       m.dialogue_characters,m.has_dialogue
FROM mash.messages m JOIN mash.machines machine USING(group_id,node_id)
LEFT JOIN mash.message_payloads p USING(group_id,node_id,id)
WHERE m.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND m.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                  WHERE (t.group_id,t.node_id,t.chat_id)=(m.group_id,m.node_id,m.chat_id));

CREATE VIEW mash_analytics_v1.memories WITH (security_barrier=true) AS
SELECT r.group_id,r.node_id,machine.instance AS source_id,r.id,r.kind,
       r.display_scope AS scope,r.revision,v.display_body->>'statement' AS body,
       to_timestamp(v.recorded_at::double precision / 1000) AS recorded_at,
       (r.analytical_nul OR v.analytical_nul) AS analytical_nul
FROM mash.records r JOIN mash.machines machine USING(group_id,node_id)
JOIN mash.record_revisions v
  ON (v.group_id,v.node_id,v.record_id,v.revision)=(r.group_id,r.node_id,r.id,r.revision)
CROSS JOIN mash_analytics_v1.authorized_scope() s
WHERE r.group_id=s.group_id AND r.node_id=ANY(s.nodes)
  AND NOT r.forgotten AND NOT EXISTS (
    SELECT 1 FROM mash.record_evidence e
    LEFT JOIN mash.message_details m
      ON (m.group_id,m.node_id,m.chat_id,m.id)=(e.group_id,e.node_id,e.chat_id,e.message_id)
    WHERE (e.group_id,e.node_id,e.record_id,e.revision)=(r.group_id,r.node_id,r.id,r.revision)
      AND (m.id IS NULL OR m.content_fingerprint<>e.fingerprint
           OR m.content IS NULL OR position(e.quote IN m.content)=0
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
ANALYZE mash.messages;

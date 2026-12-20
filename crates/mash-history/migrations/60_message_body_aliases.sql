-- Store equal bodies once within a payload. Existing values remain explicit,
-- so upgrading requires no table rewrite and preserves their display values.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '60' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

ALTER TABLE mash.message_payloads
    ALTER COLUMN projection DROP NOT NULL,
    ALTER COLUMN display_content DROP NOT NULL,
    ALTER COLUMN display_projection DROP NOT NULL;

-- A NULL projection aliases the exact canonical content. A NULL display
-- value aliases its canonical counterpart only when the writer has verified
-- byte equality after masking and NUL replacement. An empty override is
-- distinct from NULL. Keep this unscoped view private to the history owner.
CREATE VIEW mash.message_payload_values AS
SELECT group_id, node_id, id, content,
       COALESCE(projection, content) AS projection, tools, attachments,
       COALESCE(display_content, convert_from(content, 'UTF8')) COLLATE pg_catalog."default" AS display_content,
       COALESCE(display_projection, convert_from(COALESCE(projection, content), 'UTF8'))
           COLLATE pg_catalog."default" AS display_projection,
       display_tools, display_attachments, source
  FROM mash.message_payloads p;

CREATE OR REPLACE VIEW mash.message_details AS
SELECT m.group_id, m.node_id, m.id, m.chat_id, m.ordinal, m.role,
       m.context_parent, m.turn_id, m.created_at, m.content_fingerprint,
       m.analytical_nul, m.model_id, m.requested_model_id, m.dialogue_characters,
       m.has_dialogue, m.projection_present, p.content, p.projection, p.tools,
       p.attachments, p.display_content, p.display_projection, p.display_tools,
       p.display_attachments, m.origin, p.source
  FROM mash.messages m LEFT JOIN mash.message_payload_values p USING (group_id, node_id, id);

CREATE OR REPLACE VIEW mash_analytics_v1.message_analytics WITH (security_barrier='false') AS
SELECT m.group_id, m.node_id, m.source_id, m.id, m.chat_id, m.turn_id, m.ordinal, m.role,
       (SELECT p.display_content
          FROM mash.message_payload_values p
         WHERE (p.group_id,p.node_id,p.id) = (m.group_id,m.node_id,m.id)) AS content,
       (SELECT p.display_projection
          FROM mash.message_payload_values p
         WHERE (p.group_id,p.node_id,p.id) = (m.group_id,m.node_id,m.id)) AS dialogue_text,
       m.created_at, m.model_id, m.requested_model_id, m.created_at_ms, m.analytical_nul,
       m.dialogue_characters, m.has_dialogue, m.partition_key, m.origin,
       m.content_fingerprint, m.context_parent
  FROM mash.authorized_message_analytics m;

CREATE OR REPLACE VIEW mash_analytics_v1.messages WITH (security_barrier='true') AS
SELECT m.group_id, m.node_id, machine.instance AS source_id, m.id, m.chat_id, m.turn_id,
       m.ordinal, m.role, p.display_content AS content, p.display_projection AS dialogue_text,
       to_timestamp(m.created_at::double precision / 1000::double precision) AS created_at,
       m.model_id, m.requested_model_id, m.created_at AS created_at_ms, m.analytical_nul,
       m.dialogue_characters, m.has_dialogue, m.origin, m.content_fingerprint, m.context_parent
  FROM mash.messages m
  JOIN mash.machines machine USING (group_id, node_id)
  LEFT JOIN mash.message_payload_values p USING (group_id, node_id, id)
 WHERE m.group_id = (SELECT s.group_id FROM mash_analytics_v1.authorized_scope() s)
   AND m.node_id = ANY ((SELECT s.nodes FROM mash_analytics_v1.authorized_scope() s)::text[])
   AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                    WHERE (t.group_id,t.node_id,t.chat_id) = (m.group_id,m.node_id,m.chat_id));

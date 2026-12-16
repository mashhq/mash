-- Preserve source facts without changing search projections or existing rows.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '43' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

ALTER TABLE mash.chats ADD COLUMN delivery json;
ALTER TABLE mash.message_payloads ADD COLUMN source json;

CREATE OR REPLACE VIEW mash.message_details AS
 SELECT m.group_id, m.node_id, m.id, m.chat_id, m.ordinal, m.role,
    m.context_parent, m.turn_id, m.created_at, m.content_fingerprint,
    m.analytical_nul, m.model_id, m.requested_model_id, m.dialogue_characters,
    m.has_dialogue, m.projection_present, p.content, p.projection, p.tools,
    p.attachments, p.display_content, p.display_projection, p.display_tools,
    p.display_attachments, m.origin, p.source
   FROM mash.messages m LEFT JOIN mash.message_payloads p USING (group_id, node_id, id);

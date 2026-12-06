-- Drain admitted schema18 writers before publishing the new view and guard.
LOCK TABLE mash.machines IN EXCLUSIVE MODE;

-- Keep authorization inside its own barrier so an outer ORDER/LIMIT can delay
-- masked text lookup until after metadata selection. Readers cannot name this view.
CREATE VIEW mash.authorized_message_analytics WITH (security_barrier=true) AS
SELECT m.group_id,m.node_id,machine.instance AS source_id,m.id,m.chat_id,m.turn_id,m.ordinal,m.role,
       to_timestamp(m.created_at::double precision / 1000) AS created_at,
       m.model_id,m.requested_model_id,m.created_at AS created_at_ms,m.analytical_nul,
       m.dialogue_characters,m.has_dialogue,m.partition_key
FROM mash.message_analytics m JOIN mash.machines machine USING(group_id,node_id)
WHERE m.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND m.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                  WHERE (t.group_id,t.node_id,t.chat_id)=(m.group_id,m.node_id,m.chat_id));
REVOKE ALL ON mash.authorized_message_analytics FROM PUBLIC,mash_analytics_reader;

-- Every lookup depends on an authorized full canonical key. Its uniqueness
-- preserves row multiplicity, and a missing payload remains SQL NULL.
CREATE OR REPLACE VIEW mash_analytics_v1.message_analytics WITH (security_barrier=false) AS
SELECT m.group_id,m.node_id,m.source_id,m.id,m.chat_id,m.turn_id,m.ordinal,m.role,
       (SELECT p.display_content FROM mash.message_payloads p
        WHERE (p.group_id,p.node_id,p.id)=(m.group_id,m.node_id,m.id)) AS content,
       (SELECT p.display_projection FROM mash.message_payloads p
        WHERE (p.group_id,p.node_id,p.id)=(m.group_id,m.node_id,m.id)) AS dialogue_text,
       m.created_at,m.model_id,m.requested_model_id,m.created_at_ms,m.analytical_nul,
       m.dialogue_characters,m.has_dialogue,m.partition_key
FROM mash.authorized_message_analytics m;

CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '19' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

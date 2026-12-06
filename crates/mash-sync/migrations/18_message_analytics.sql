-- Canonical identities and ordinal constraints remain on the metadata heap.
-- The analytical copy shares the history transaction and chat deletion cascade.
-- Wait for transactions admitted by the machine-row lock before backfilling.
LOCK TABLE mash.machines IN EXCLUSIVE MODE;
LOCK TABLE mash.chats,mash.messages IN SHARE ROW EXCLUSIVE MODE;
CREATE TABLE mash.message_analytics (
    LIKE mash.messages INCLUDING DEFAULTS INCLUDING CONSTRAINTS,
    partition_key bigint NOT NULL CHECK (partition_key=coalesce(created_at,0)),
    PRIMARY KEY (group_id,node_id,id,partition_key),
    FOREIGN KEY (group_id,node_id,chat_id)
        REFERENCES mash.chats(group_id,node_id,id) ON DELETE CASCADE
);
SELECT public.create_hypertable(
    'mash.message_analytics',public.by_range('partition_key',604800000::bigint)
);
CREATE INDEX message_analytics_chat ON mash.message_analytics(group_id,node_id,chat_id);
ALTER TABLE mash.message_analytics SET (
    timescaledb.enable_columnstore=true,
    timescaledb.segmentby='group_id,node_id,role',
    timescaledb.orderby='partition_key,id'
);

INSERT INTO mash.message_analytics(
    group_id,node_id,id,chat_id,ordinal,role,context_parent,turn_id,created_at,
    content_fingerprint,analytical_nul,model_id,requested_model_id,
    dialogue_characters,has_dialogue,projection_present,partition_key
)
SELECT group_id,node_id,id,chat_id,ordinal,role,context_parent,turn_id,created_at,
       content_fingerprint,analytical_nul,model_id,requested_model_id,
       dialogue_characters,has_dialogue,projection_present,coalesce(created_at,0)
FROM mash.messages;

CREATE FUNCTION mash.analytics_now() RETURNS bigint
LANGUAGE sql STABLE SET search_path=pg_catalog
AS $$ SELECT floor(extract(epoch FROM statement_timestamp())*1000)::bigint $$;
REVOKE ALL ON FUNCTION mash.analytics_now() FROM PUBLIC,mash_analytics_reader;
SELECT public.set_integer_now_func('mash.message_analytics','mash.analytics_now');
CALL public.add_columnstore_policy('mash.message_analytics',after=>604800000::bigint);

CREATE VIEW mash_analytics_v1.message_analytics WITH (security_barrier=true) AS
SELECT m.group_id,m.node_id,machine.instance AS source_id,m.id,m.chat_id,m.turn_id,m.ordinal,m.role,
       p.display_content AS content,p.display_projection AS dialogue_text,
       to_timestamp(m.created_at::double precision / 1000) AS created_at,
       m.model_id,m.requested_model_id,m.created_at AS created_at_ms,m.analytical_nul,
       m.dialogue_characters,m.has_dialogue,m.partition_key
FROM mash.message_analytics m JOIN mash.machines machine USING(group_id,node_id)
LEFT JOIN mash.message_payloads p USING(group_id,node_id,id)
WHERE m.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND m.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                  WHERE (t.group_id,t.node_id,t.chat_id)=(m.group_id,m.node_id,m.chat_id));
REVOKE ALL ON mash.message_analytics FROM PUBLIC,mash_analytics_reader;
GRANT SELECT ON mash_analytics_v1.message_analytics TO mash_analytics_reader;

-- A build advertises its embedded schema on its own connections. Existing
-- schema17 pools cannot commit canonical changes after this migration.
CREATE FUNCTION mash.require_current_writer() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '18' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;
REVOKE ALL ON FUNCTION mash.require_current_writer() FROM PUBLIC,mash_analytics_reader;
CREATE TRIGGER current_writer BEFORE INSERT OR UPDATE OR DELETE OR TRUNCATE
ON mash.machines FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
CREATE TRIGGER current_writer BEFORE INSERT OR UPDATE OR DELETE OR TRUNCATE
ON mash.chats FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
CREATE TRIGGER current_writer BEFORE INSERT OR UPDATE OR DELETE OR TRUNCATE
ON mash.messages FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
ANALYZE mash.message_analytics;

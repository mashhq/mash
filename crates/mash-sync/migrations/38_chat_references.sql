-- Exact derived identifiers, never searchable tool text. No search rebuild.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '38' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

ALTER TABLE mash.chats ADD COLUMN references_version integer NOT NULL DEFAULT 0;
CREATE INDEX chats_references_pending ON mash.chats(group_id,node_id,id)
    WHERE references_version=0;
CREATE TABLE mash.chat_references (
    group_id text NOT NULL,
    node_id text NOT NULL,
    chat_id text NOT NULL,
    id text NOT NULL,
    message_id text NOT NULL,
    kind text NOT NULL CHECK (kind IN ('pull_request','issue','commit','file')),
    repository text NOT NULL,
    key text NOT NULL,
    relation text NOT NULL CHECK (relation IN ('made','edited','read','mentioned')),
    PRIMARY KEY (group_id,node_id,chat_id,id),
    FOREIGN KEY (group_id,node_id,chat_id) REFERENCES mash.chats(group_id,node_id,id) ON DELETE CASCADE,
    FOREIGN KEY (group_id,node_id,message_id) REFERENCES mash.messages(group_id,node_id,id) ON DELETE CASCADE
);
CREATE INDEX chat_references_lookup ON mash.chat_references(group_id,kind,key text_pattern_ops);
CREATE INDEX chat_references_message ON mash.chat_references(group_id,node_id,message_id);
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.chat_references
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

CREATE VIEW mash_analytics_v1.references WITH (security_barrier=true) AS
SELECT r.group_id,r.node_id,m.instance AS source_id,r.chat_id,r.message_id,
       r.kind,r.repository,r.key,r.relation
FROM mash.chat_references r JOIN mash.machines m USING(group_id,node_id)
WHERE r.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND r.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[]);
GRANT SELECT ON mash_analytics_v1.references TO mash_analytics_reader;

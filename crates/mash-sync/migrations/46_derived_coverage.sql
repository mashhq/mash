-- Coverage of derived fields: for each chat, whether the rows a rule derives
-- were made by its current version. The versions are written by the service
-- as it starts, from the rules it derives with (src/history/activity.rs).
-- No history or search row changes.

-- Fence the previous release's writers: this build advertises schema 46.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '46' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

CREATE TABLE mash.derivation_versions (
    name text PRIMARY KEY CHECK (name <> ''),
    version integer NOT NULL CHECK (version >= 1)
);
INSERT INTO mash.derivation_versions(name,version)
    VALUES ('sessions',1),('activity_spans',1),('programs',1),('references',1);
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.derivation_versions
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

-- One row per chat and derived or annotated field. A derived field is
-- current when the service's current rule made it, stale when an older one
-- did, missing when none has yet. Annotations (schema 44) read from the
-- chat's latest annotation: current while the chat keeps the fingerprint it
-- was written for, stale after, failed or excluded as written, and missing
-- when the chat has none.
CREATE VIEW mash_analytics_v1.coverage WITH (security_barrier=true) AS
SELECT c.group_id,c.node_id,machine.instance AS source_id,c.id AS chat_id,f.field,
       CASE WHEN f.version=0 THEN 'missing' WHEN f.version<d.version THEN 'stale' ELSE 'current' END AS state,
       f.version,d.version AS current_version
FROM mash.chats c
JOIN mash.machines machine USING(group_id,node_id)
CROSS JOIN LATERAL (VALUES ('sessions',c.sessions_version),('activity_spans',c.spans_version),
                           ('programs',c.programs_version),('references',c.references_version)) f(field,version)
JOIN mash.derivation_versions d ON d.name=f.field
WHERE c.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND c.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones forgotten
                  WHERE (forgotten.group_id,forgotten.node_id,forgotten.chat_id)=(c.group_id,c.node_id,c.id))
UNION ALL
SELECT c.group_id,c.node_id,machine.instance AS source_id,c.id AS chat_id,'annotations' AS field,
       CASE WHEN a.chat_id IS NULL THEN 'missing'
            WHEN a.input_digest IS DISTINCT FROM c.fingerprint THEN 'stale'
            WHEN a.status='ok' THEN 'current'
            ELSE a.status END AS state,
       coalesce(a.annotator_version,0) AS version,NULL::integer AS current_version
FROM mash.chats c
JOIN mash.machines machine USING(group_id,node_id)
LEFT JOIN LATERAL (SELECT x.chat_id,x.input_digest,x.status,x.annotator_version
                   FROM mash.chat_annotations x
                   WHERE (x.group_id,x.node_id,x.chat_id)=(c.group_id,c.node_id,c.id)
                     AND x.annotator='chat_facets'
                   ORDER BY x.written_at DESC,x.annotator_version DESC,x.model,x.input_digest
                   LIMIT 1) a ON true
WHERE c.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND c.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones forgotten
                  WHERE (forgotten.group_id,forgotten.node_id,forgotten.chat_id)=(c.group_id,c.node_id,c.id));
GRANT SELECT ON mash_analytics_v1.coverage TO mash_analytics_reader;

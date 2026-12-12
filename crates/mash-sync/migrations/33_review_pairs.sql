-- Schema 32: a reviewed pair may be on two machines. The queue suggests two
-- current records that may conflict wherever in the group they were saved,
-- and the person settles such a pair as they settle a linked contradiction:
-- `holds` on the one that holds, an implied `withdraw` on the other, or
-- `both_hold` on each. Each row stays under the machine that owns its record;
-- `related_node` names the machine of the other record when it is not that
-- one. It upgrades the previous schema in place and in one transaction; no
-- stored row changes.

-- Fence the previous release's writers: this build advertises schema 32.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog'
    AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '32' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- Null: the other record is on the record's own machine, as every pair of
-- schema 31 is.
ALTER TABLE mash.record_reviews ADD COLUMN related_node text;
ALTER TABLE mash.record_reviews ADD CONSTRAINT record_reviews_related_node_check CHECK (((related_node IS NULL) OR ((related_id IS NOT NULL) AND (related_node <> node_id))));

-- One decision of a kind per revision, and per pair for the pair's actions.
DROP INDEX mash.record_reviews_decision;
CREATE UNIQUE INDEX record_reviews_decision ON mash.record_reviews USING btree (group_id, node_id, record_id, revision, action, COALESCE(related_node, ''::text), COALESCE(related_id, ''::text));
-- Forgetting a record removes the reviews that name it as the other record,
-- on whichever machine they are.
DROP INDEX mash.record_reviews_related;
CREATE INDEX record_reviews_related ON mash.record_reviews USING btree (group_id, COALESCE(related_node, node_id), related_id) WHERE (related_id IS NOT NULL);

-- The released view keeps its columns and gains one last: the machine that
-- holds the other record of a pair.
CREATE OR REPLACE VIEW mash_analytics_v1.memory_reviews WITH (security_barrier='true') AS
 SELECT d.group_id,
    d.node_id,
    r.source_id,
    d.record_id,
    d.revision,
    d.action,
    to_timestamp(((d.reviewed_at)::double precision / (1000)::double precision)) AS reviewed_at,
    d.via,
    d.reviewer_node AS reviewer_machine,
    d.related_id,
    (d.revision = r.revision) AS applies,
    r.machine,
        CASE
            WHEN (d.related_id IS NOT NULL) THEN COALESCE(d.related_node, d.node_id)
            ELSE NULL::text
        END AS related_machine
   FROM (mash.record_reviews d
     JOIN mash_analytics_v1.memory_records r ON (((r.group_id = d.group_id) AND (r.node_id = d.node_id) AND (r.id = d.record_id))));

GRANT SELECT ON TABLE mash_analytics_v1.memory_reviews TO mash_analytics_reader;

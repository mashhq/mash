-- Schema 48: each scan records how much of its agent's history it reads:
-- everything in the configured range, a more recent range (--since-days),
-- or only the files holding named sessions, as a memory save reads the
-- session it cites. History coverage took each agent's latest scan, so a
-- narrow scan that finished hid an earlier incomplete scan of everything.
-- Now the latest scan of everything decides, and a narrow scan can only add
-- incompleteness until the next one. Scans recorded before count as scans
-- of everything, as they were counted.
--
-- No stored history changes and no search view is invalidated. It upgrades
-- the previous schema in place and in one transaction.

CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '48' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

ALTER TABLE mash.ingestion_scans
    ADD COLUMN selection text DEFAULT 'everything' NOT NULL
    CHECK (selection IN ('everything','recent','sessions'));

-- Coverage reads an agent's scans in the order they started.
CREATE INDEX ingestion_scans_by_start
    ON mash.ingestion_scans (group_id,node_id,provider,start_sequence);

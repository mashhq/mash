-- Schema 41: a source attempt that sends only the lineage entries that
-- changed since its base, and the digest the whole lineage must then have
-- (GitHub #351). It upgrades schema 40 in place and in one transaction.
--
-- No stored row changes; attempts are staging and never read by search or
-- the analytical reader.

-- Fence the previous release's writers first, as every schema does.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '41' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

ALTER TABLE mash.ingestion_attempts
    ADD COLUMN base_lineage text,
    ADD CONSTRAINT ingestion_attempts_base_lineage CHECK (base_lineage IS NULL OR base_messages IS NOT NULL);

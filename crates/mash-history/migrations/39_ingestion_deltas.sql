-- Schema 39: what a commit needs to write only what changed (GitHub #351).
-- It upgrades schema 38 in place and in one transaction.
--
-- No stored row changes. Rows written before it have no digest or chain
-- value; the next commit of their chat or source treats them as changed and
-- rewrites them once, which is what every commit did before. Nothing derived
-- for search reads these columns, and the analytical reader is granted none.

-- Fence the previous release's writers first, as every schema does.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '39' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- A digest of every value a message row and its payload were written with,
-- except the ordinal (history/writing/message.rs). An equal digest means the
-- rebuilt chat would write the same row.
ALTER TABLE mash.messages ADD COLUMN digest text;

-- The chain value after each source message: BLAKE3 of the previous value
-- and of the message's JSON as the client sent it
-- (mash_ingest::ingestion::chain). Equal values mean equal prefixes.
ALTER TABLE mash.source_messages ADD COLUMN chain text;
ALTER TABLE mash.ingestion_messages ADD COLUMN digest text;

-- The committed prefix a source attempt continues, when it sends a delta.
ALTER TABLE mash.ingestion_attempts
    ADD COLUMN base_messages bigint CHECK (base_messages > 0),
    ADD COLUMN base_chain text,
    ADD CONSTRAINT ingestion_attempts_base CHECK ((base_messages IS NULL) = (base_chain IS NULL));

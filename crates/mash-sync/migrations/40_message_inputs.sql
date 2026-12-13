-- Schema 40: what each message row was written from (GitHub #351). It
-- upgrades schema 39 in place and in one transaction.
--
-- No stored row changes. A row written before it has no input digest; the
-- next write of its chat compares it by its written digest, as schema 39
-- does, and records the input then. Nothing derived for search reads this
-- column, and the analytical reader is granted nothing.

-- Fence the previous release's writers first, as every schema does.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '40' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- A digest of the message as given to the writer, its ordinal included, the
-- chat's NUL flag, the writer's statement and code and the masking rules
-- (history/writing/message.rs). An equal digest means the writer would
-- write the same row, so it is kept without masking the message again.
ALTER TABLE mash.messages ADD COLUMN input text;

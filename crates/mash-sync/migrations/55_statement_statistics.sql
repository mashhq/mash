-- Schema 55: statement statistics for diagnosis. The service's PostgreSQL
-- preloads the contrib module pg_stat_statements (natively and in the
-- Compose stack); its functions and views live in mash_diagnostics, a
-- schema only the history's owner uses. The analytical reader has no USAGE
-- on it and is never granted pg_read_all_stats, so the statements' text,
-- which is history, never reaches an analytical query. `forget` and
-- clearing usage reset the statistics after they commit, and
-- `mash-server --top-statements` reads them.
--
-- The module can only be created by a superuser: the owner the stack
-- creates is one. A database whose owner is not, or whose PostgreSQL lacks
-- the module, keeps the empty schema and works as before.
--
-- No stored row changes and no search view is invalidated.

CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '55' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

CREATE SCHEMA mash_diagnostics;
REVOKE ALL ON SCHEMA mash_diagnostics FROM PUBLIC;

DO $$
BEGIN
    IF (SELECT rolsuper FROM pg_catalog.pg_roles WHERE rolname=current_user)
       AND EXISTS (SELECT 1 FROM pg_catalog.pg_available_extensions WHERE name='pg_stat_statements')
       AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_extension WHERE extname='pg_stat_statements') THEN
        CREATE EXTENSION pg_stat_statements SCHEMA mash_diagnostics;
        -- The module grants its views to PUBLIC; the schema already hides
        -- them, and this keeps them hidden if it were ever granted.
        REVOKE ALL ON ALL TABLES IN SCHEMA mash_diagnostics FROM PUBLIC;
        REVOKE ALL ON ALL FUNCTIONS IN SCHEMA mash_diagnostics FROM PUBLIC;
    END IF;
END
$$;

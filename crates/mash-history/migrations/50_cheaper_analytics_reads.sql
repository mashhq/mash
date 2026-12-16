-- Cheaper analytics requests: an index of the messages holding a NUL and an
-- unlogged table of request authorizations. No history or search row
-- changes.

-- Fence the previous release's writers: this build advertises schema 50.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '50' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- Few messages hold a NUL, and every analytical request asks whether its
-- selection has one: an index of just those answers without a scan.
CREATE INDEX message_analytics_nul ON mash.message_analytics(group_id,node_id,chat_id)
    WHERE analytical_nul;

-- Each analytics request installs and clears its reader's authorization in
-- this table. The rows live as long as one request, so they need no WAL:
-- committing them synchronously made every request wait on a disk flush,
-- which on a busy disk took seconds. After a crash the table is empty, as
-- every request it held has ended.
ALTER TABLE mash.analytics_context SET UNLOGGED;

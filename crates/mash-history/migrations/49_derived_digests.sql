-- A digest on each derived row: the service compares a chat's derived rows
-- by identifier and digest instead of reading them back whole. Rows written
-- before have none and are written again the next time their chat is. No
-- history or search row changes.

-- Fence the previous release's writers: this build advertises schema 49.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '49' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

ALTER TABLE mash.turns ADD COLUMN digest text;
ALTER TABLE mash.tool_activity ADD COLUMN digest text;
ALTER TABLE mash.chat_sessions ADD COLUMN digest text;
ALTER TABLE mash.chat_activity_spans ADD COLUMN digest text;

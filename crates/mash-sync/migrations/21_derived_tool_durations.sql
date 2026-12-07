-- Drain admitted schema20 writers before publishing the new vocabulary and guard.
LOCK TABLE mash.machines IN EXCLUSIVE MODE;

-- A tool call whose agent recorded no runtime gets one estimated from the
-- timestamps of its call and result messages. It is named apart from a
-- recorded measurement in both columns. Stored rows are unchanged: analytical
-- queries compute the same estimate when they read, and a chat's rows are
-- rewritten the next time that chat is.
ALTER TABLE mash.tool_activity
    DROP CONSTRAINT tool_activity_duration_source_check,
    DROP CONSTRAINT tool_activity_duration_status_check,
    ADD CONSTRAINT tool_activity_duration_source_check
        CHECK (duration_source IN ('provider','execution_boundaries','message_boundaries')),
    ADD CONSTRAINT tool_activity_duration_status_check
        CHECK (duration_status IN ('measured','derived','missing','ambiguous'));

CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '21' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- Admit the concrete custom-agent inbox adapter. Existing history and search
-- documents remain valid; no payload, vector or history is rewritten.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '42' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

ALTER TABLE mash.chats DROP CONSTRAINT chats_provider_check;
ALTER TABLE mash.chats ADD CONSTRAINT chats_provider_check CHECK (
    provider IN ('claude-code','codex','opencode','copilot','cursor','antigravity','custom')
);

-- Admit Grok Build history. Grok Build is the renamed Cursor agent line; its
-- session stores are read by the Cursor connector family and published under
-- their own provider identity. Existing history remains valid; no payload,
-- vector or history is rewritten.
SET lock_timeout = '10s';
SET statement_timeout = '60s';
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '61' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- The replacement check is a strict superset of the one it replaces and the
-- swap happens inside this migration's transaction, so no committed state
-- ever lacks the provider guarantee.
-- squawk-ignore ban-drop-constraint
ALTER TABLE mash.chats DROP CONSTRAINT chats_provider_check;
-- squawk-ignore constraint-missing-not-valid
ALTER TABLE mash.chats ADD CONSTRAINT chats_provider_check CHECK (
    provider IN ('claude-code','codex','opencode','copilot','cursor','antigravity','custom','grok')
);

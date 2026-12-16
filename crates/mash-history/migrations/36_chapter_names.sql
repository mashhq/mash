-- Schema 36: the summary and chapter names Mashy writes for a chat when the
-- person presses Summarize. They are a derived cache of the chat's own
-- dialogue, written by a dashboard and kept here so every dashboard, `view`
-- and MCP `view` in the group shows them without asking a model again. Each
-- name is kept with the boundaries of the chapter it names, and the summary
-- with a digest of all of them: the service serves a name only while its
-- chapter has those boundaries, and the summary only while every chapter
-- does. They refer to the machine, not the chat row, because writing a chat
-- replaces its row: forgetting the chat, or the chat losing its last source,
-- deletes them explicitly, and removing the machine deletes them with it. It
-- upgrades the previous schema in place and in one transaction.
--
-- No stored row changes. Nothing derived for search reads these tables, so no
-- search view is invalidated, and the analytical reader is granted nothing.

-- Fence the previous release's writers first, as every schema does.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog'
    AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '36' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

CREATE TABLE mash.chapter_summaries (
    group_id text NOT NULL,
    node_id text NOT NULL,
    chat_id text NOT NULL,
    -- A digest of every chapter's boundaries when the summary was written.
    outline text NOT NULL CHECK (char_length(outline) = 64),
    summary text NOT NULL CHECK (char_length(summary) BETWEEN 1 AND 2000),
    written_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (group_id,node_id,chat_id),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines(group_id,node_id) ON DELETE CASCADE
);

CREATE TABLE mash.chapter_names (
    group_id text NOT NULL,
    node_id text NOT NULL,
    chat_id text NOT NULL,
    -- The chapter's first message, last ordinal and size when it was named.
    message_id text NOT NULL,
    last_ordinal bigint NOT NULL,
    messages bigint NOT NULL CHECK (messages > 0),
    title text NOT NULL CHECK (char_length(title) BETWEEN 1 AND 200),
    description text NOT NULL CHECK (char_length(description) BETWEEN 1 AND 500),
    PRIMARY KEY (group_id,node_id,chat_id,message_id),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines(group_id,node_id) ON DELETE CASCADE
);

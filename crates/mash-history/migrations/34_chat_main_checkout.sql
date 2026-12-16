-- Schema 34: a chat's main checkout. Indexing reads, with the user's own
-- `git`, the top folder of the main checkout a chat's folder belongs to when
-- that is another folder: the main checkout of a linked worktree, or the top
-- of the checkout a subfolder is in. A chat without a repository address then
-- belongs to the project of that folder, as the live client's does, so a
-- worktree's chats group with its main checkout. It upgrades the previous
-- schema in place and in one transaction.
--
-- No stored row changes. Chats indexed before this schema have no main
-- checkout until their source changes and is sent again; they keep their own
-- folder meanwhile. Nothing derived from a chat for search reads the column,
-- so no search view is invalidated.

-- Fence the previous release's writers first, as every schema does.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog'
    AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '34' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- Bytes, like the chat's own folder, because agents record folders as they
-- find them. Nullable without a default: no table rewrite.
ALTER TABLE mash.chats ADD COLUMN main_project bytea;

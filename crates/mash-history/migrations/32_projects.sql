-- Schema 32: projects. A project's key is its repository address in the
-- one spelling the service compares addresses by. Two small group-scoped
-- tables say what else belongs to a project and what the person calls it.
-- It upgrades the previous schema in place and in one transaction.
--
-- No stored row changes and nothing is added to a chat or a record: which
-- project a record belongs to is resolved when it is read, from its scope
-- and these aliases, so removing an alias undoes it. A record revision
-- gains the scope a move took it from.

-- Fence the previous release's writers first, as every schema does.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog'
    AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '32' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- What the person calls a project. A project needs no row: without one it
-- is called after its repository. `colour` is a dashboard palette role and
-- `icon` a name from the fixed topic-icon list; both lists grow, so the
-- service validates them.
CREATE TABLE mash.projects (
    group_id text NOT NULL,
    key text NOT NULL,
    name text,
    colour text,
    icon text,
    created_at bigint NOT NULL,
    updated_at bigint NOT NULL,
    CONSTRAINT projects_group_id_check CHECK ((group_id <> ''::text)),
    CONSTRAINT projects_key_check CHECK ((key <> ''::text)),
    CONSTRAINT projects_name_check CHECK (((name IS NULL) OR ((name <> ''::text) AND (octet_length(name) <= 120)))),
    CONSTRAINT projects_described_check CHECK (((name IS NOT NULL) OR (colour IS NOT NULL) OR (icon IS NOT NULL))),
    PRIMARY KEY (group_id, key)
);

-- One alias: this address or folder belongs to that project. An address
-- names no machine (`node_id` is empty); a folder is one machine's absolute
-- path. `source` is `detected` for a rename the service saw (the same folder
-- on one machine under a new address that kept the repository's name or
-- owner) and `confirmed` for a row the person made. A confirmed row naming
-- its own address says the address stands alone and is not joined again.
CREATE TABLE mash.project_aliases (
    group_id text NOT NULL,
    kind text NOT NULL,
    node_id text NOT NULL,
    value text NOT NULL,
    project_key text NOT NULL,
    source text NOT NULL,
    created_at bigint NOT NULL,
    CONSTRAINT project_aliases_group_id_check CHECK ((group_id <> ''::text)),
    CONSTRAINT project_aliases_kind_check CHECK ((kind = ANY (ARRAY['repository'::text, 'folder'::text]))),
    CONSTRAINT project_aliases_node_check CHECK (((kind = 'folder'::text) = (node_id <> ''::text))),
    CONSTRAINT project_aliases_value_check CHECK (((value <> ''::text) AND (project_key <> ''::text))),
    CONSTRAINT project_aliases_source_check CHECK ((source = ANY (ARRAY['detected'::text, 'confirmed'::text]))),
    PRIMARY KEY (group_id, kind, node_id, value)
);

-- A revision written by moving a record keeps the scope the record had
-- before, so its history shows the move and moving back undoes it.
-- Nullable without a default: no table rewrite.
ALTER TABLE mash.record_revisions ADD COLUMN moved_from text;

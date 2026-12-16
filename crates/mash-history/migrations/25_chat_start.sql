-- Schema 25: how each chat began. It upgrades schema 24 in place and in one
-- transaction; SQLx refuses a ledger that records a schema this build does
-- not contain, before applying anything.
--
-- Rows already stored read 'unknown': the evidence lies in the agents' own
-- files, which the history database does not keep. This release's
-- interpretation version marks every stored contribution outdated, so the
-- next `mash index` rereads the sources and replaces each chat with the start
-- its records show. Chat and message identity, text and search do not change.

-- Fence the previous release's writers first: after this commits, none of
-- them can add a chat whose start this build has not decided.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog'
    AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '25' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- A constant default adds the columns without rewriting the table.
ALTER TABLE mash.chats
    ADD COLUMN started text DEFAULT 'unknown'::text NOT NULL,
    ADD COLUMN started_via text,
    ADD CONSTRAINT chats_started_check CHECK ((started = ANY (ARRAY['interactive'::text, 'headless'::text, 'unknown'::text]))),
    ADD CONSTRAINT chats_started_via_check CHECK (((started_via IS NULL) OR ((started_via <> ''::text) AND (char_length(started_via) <= 64))));

-- The view keeps its columns and options and gains the start last.
CREATE OR REPLACE VIEW mash_analytics_v1.chats WITH (security_barrier='true') AS
 SELECT c.group_id,
    c.node_id,
    m.instance AS source_id,
    c.id,
    c.provider AS agent,
    c.display_title AS title,
    c.display_project AS project,
    c.display_repository AS repository,
    to_timestamp(((c.created_at)::double precision / (1000)::double precision)) AS started_at,
    to_timestamp(((c.updated_at)::double precision / (1000)::double precision)) AS updated_at,
    (c.subagent IS NOT NULL) AS is_subagent,
    c.analytical_nul,
    c.started,
    c.started_via
   FROM (mash.chats c
     JOIN mash.machines m USING (group_id, node_id))
  WHERE ((c.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))) AND (c.node_id = ANY (( SELECT authorized_scope.nodes
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))::text[])) AND (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones t
          WHERE ((t.group_id = c.group_id) AND (t.node_id = c.node_id) AND (t.chat_id = c.id))))));

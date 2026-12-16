-- Schema 24: who put each message into its chat. It upgrades schema 23 in
-- place and in one transaction; SQLx refuses a ledger that records a schema
-- this build does not contain, before applying anything.
--
-- Rows already stored read 'person': the evidence lies in the agents' own
-- files, which the history database does not keep. This release's
-- interpretation version marks every stored contribution outdated, so the
-- next `mash index` rereads the sources and replaces each chat with origins
-- decided from them. Message identity, ancestry and text do not change.

-- Fence the previous release's writers first: after this commits, none of
-- them can add a message whose origin this build has not decided.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog'
    AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '24' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- A constant default adds the columns without rewriting either table.
ALTER TABLE mash.messages
    ADD COLUMN origin text DEFAULT 'person'::text NOT NULL,
    ADD CONSTRAINT messages_origin_check CHECK (((origin = ANY (ARRAY['person'::text, 'harness'::text, 'notification'::text, 'agent'::text, 'program'::text, 'schedule'::text])) AND ((origin = 'person'::text) OR (role = 'user'::text))));

ALTER TABLE mash.message_analytics
    ADD COLUMN origin text DEFAULT 'person'::text NOT NULL,
    ADD CONSTRAINT message_analytics_origin_check CHECK (((origin = ANY (ARRAY['person'::text, 'harness'::text, 'notification'::text, 'agent'::text, 'program'::text, 'schedule'::text])) AND ((origin = 'person'::text) OR (role = 'user'::text))));

-- Each view keeps its columns and options and gains origin last.
CREATE OR REPLACE VIEW mash.message_details AS
 SELECT m.group_id,
    m.node_id,
    m.id,
    m.chat_id,
    m.ordinal,
    m.role,
    m.context_parent,
    m.turn_id,
    m.created_at,
    m.content_fingerprint,
    m.analytical_nul,
    m.model_id,
    m.requested_model_id,
    m.dialogue_characters,
    m.has_dialogue,
    m.projection_present,
    p.content,
    p.projection,
    p.tools,
    p.attachments,
    p.display_content,
    p.display_projection,
    p.display_tools,
    p.display_attachments,
    m.origin
   FROM (mash.messages m
     LEFT JOIN mash.message_payloads p USING (group_id, node_id, id));

CREATE OR REPLACE VIEW mash.authorized_message_analytics WITH (security_barrier='true') AS
 SELECT m.group_id,
    m.node_id,
    machine.instance AS source_id,
    m.id,
    m.chat_id,
    m.turn_id,
    m.ordinal,
    m.role,
    to_timestamp(((m.created_at)::double precision / (1000)::double precision)) AS created_at,
    m.model_id,
    m.requested_model_id,
    m.created_at AS created_at_ms,
    m.analytical_nul,
    m.dialogue_characters,
    m.has_dialogue,
    m.partition_key,
    m.origin
   FROM (mash.message_analytics m
     JOIN mash.machines machine USING (group_id, node_id))
  WHERE ((m.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))) AND (m.node_id = ANY (( SELECT authorized_scope.nodes
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))::text[])) AND (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones t
          WHERE ((t.group_id = m.group_id) AND (t.node_id = m.node_id) AND (t.chat_id = m.chat_id))))));

CREATE OR REPLACE VIEW mash_analytics_v1.message_analytics WITH (security_barrier='false') AS
 SELECT group_id,
    node_id,
    source_id,
    id,
    chat_id,
    turn_id,
    ordinal,
    role,
    ( SELECT p.display_content
           FROM mash.message_payloads p
          WHERE ((p.group_id = m.group_id) AND (p.node_id = m.node_id) AND (p.id = m.id))) AS content,
    ( SELECT p.display_projection
           FROM mash.message_payloads p
          WHERE ((p.group_id = m.group_id) AND (p.node_id = m.node_id) AND (p.id = m.id))) AS dialogue_text,
    created_at,
    model_id,
    requested_model_id,
    created_at_ms,
    analytical_nul,
    dialogue_characters,
    has_dialogue,
    partition_key,
    origin
   FROM mash.authorized_message_analytics m;

CREATE OR REPLACE VIEW mash_analytics_v1.messages WITH (security_barrier='true') AS
 SELECT m.group_id,
    m.node_id,
    machine.instance AS source_id,
    m.id,
    m.chat_id,
    m.turn_id,
    m.ordinal,
    m.role,
    p.display_content AS content,
    p.display_projection AS dialogue_text,
    to_timestamp(((m.created_at)::double precision / (1000)::double precision)) AS created_at,
    m.model_id,
    m.requested_model_id,
    m.created_at AS created_at_ms,
    m.analytical_nul,
    m.dialogue_characters,
    m.has_dialogue,
    m.origin
   FROM ((mash.messages m
     JOIN mash.machines machine USING (group_id, node_id))
     LEFT JOIN mash.message_payloads p USING (group_id, node_id, id))
  WHERE ((m.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))) AND (m.node_id = ANY (( SELECT authorized_scope.nodes
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))::text[])) AND (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones t
          WHERE ((t.group_id = m.group_id) AND (t.node_id = m.node_id) AND (t.chat_id = m.chat_id))))));

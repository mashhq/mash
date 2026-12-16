-- Schema 26: each message's content fingerprint in the analytical views, and
-- an index that reads a period's dialogue without visiting the table. It
-- upgrades schema 25 in place and in one transaction; SQLx refuses a ledger
-- that records a schema this build does not contain, before applying anything.
--
-- No stored row changes. The fingerprint is the one each message already
-- keeps; "Your month" sums a hash of it, with the message's identity, over a
-- period's dialogue to tell whether the period's facts can be served again
-- without reading its history (app/core/insights/reflection_fingerprint.rs).

-- Fence the previous release's writers: this build advertises schema 26.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog'
    AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '26' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- A period's dialogue, in time order, with every column the fingerprint and
-- its scope read, so an index-only scan answers it: a month of dialogue is a
-- tenth of the month's messages, the rest being tool traffic.
CREATE INDEX message_analytics_dialogue_time ON mash.message_analytics
    USING btree (group_id, partition_key)
    INCLUDE (node_id, chat_id, id, role, origin, ordinal, created_at,
             dialogue_characters, content_fingerprint)
    WHERE has_dialogue;

-- Each view keeps its columns and options and gains the fingerprint last.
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
    m.origin,
    m.content_fingerprint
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
    origin,
    content_fingerprint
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
    m.origin,
    m.content_fingerprint
   FROM ((mash.messages m
     JOIN mash.machines machine USING (group_id, node_id))
     LEFT JOIN mash.message_payloads p USING (group_id, node_id, id))
  WHERE ((m.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))) AND (m.node_id = ANY (( SELECT authorized_scope.nodes
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))::text[])) AND (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones t
          WHERE ((t.group_id = m.group_id) AND (t.node_id = m.node_id) AND (t.chat_id = m.chat_id))))));

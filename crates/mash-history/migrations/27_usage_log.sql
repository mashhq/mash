-- Schema 27: the usage log, a record of each history read the service
-- answered (a search, a view, a page of a chat, a chat list, a memory list,
-- lookup or recall), with who asked, what they asked and which chats,
-- messages and memories the answer named. It upgrades schema 26 in place and
-- in one transaction; no stored history row changes.
--
-- The log is not history: nothing here is exported, searched or replayed.
-- The service deletes events older than its retention, every event that
-- named a chat or was made from it when that chat is forgotten, and every
-- event that named a memory when it is forgotten (src/history/usage.rs).
-- Query text is masked like displayed history before it is stored.

-- Fence the previous release's writers: this build advertises schema 27.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog'
    AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '27' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- One event per answered read, kept by the machine whose credential asked.
-- `results` is a bounded array of references, each naming the machine that
-- holds it and a chat, message or memory: {"node","chat","message",
-- "record","rank","via"}. A reference without a rank was named by the
-- request rather than returned.
CREATE TABLE mash.usage_events (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id bigint GENERATED ALWAYS AS IDENTITY,
    occurred_at bigint NOT NULL,
    operation text NOT NULL,
    caller text,
    client text,
    client_version text,
    mash_version text,
    caller_session text,
    query text,
    parameters jsonb DEFAULT '{}'::jsonb NOT NULL,
    outcome text NOT NULL,
    error_kind text,
    result_count bigint,
    results jsonb DEFAULT '[]'::jsonb NOT NULL,
    latency_ms bigint NOT NULL,
    CONSTRAINT usage_events_operation_check CHECK ((operation <> ''::text)),
    CONSTRAINT usage_events_outcome_check CHECK ((outcome = ANY (ARRAY['ok'::text, 'error'::text]))),
    CONSTRAINT usage_events_results_check CHECK ((jsonb_typeof(results) = 'array'::text)),
    CONSTRAINT usage_events_latency_check CHECK ((latency_ms >= 0)),
    PRIMARY KEY (group_id, node_id, id),
    FOREIGN KEY (group_id, node_id) REFERENCES mash.machines(group_id, node_id) ON DELETE CASCADE
);

-- Retention deletes by age; forgetting finds the events naming a chat or
-- memory, and those the forgotten chat made.
CREATE INDEX usage_events_age ON mash.usage_events USING btree (occurred_at);
CREATE INDEX usage_events_results ON mash.usage_events USING gin (results jsonb_path_ops);
CREATE INDEX usage_events_caller_session ON mash.usage_events
    USING btree (group_id, node_id, caller_session) WHERE (caller_session IS NOT NULL);

-- The analytical views, scoped like every other: the authorized group and
-- machines, by the machine that asked. A reference to a chat forgotten
-- while its event was being written is never shown.
CREATE VIEW mash_analytics_v1.usage WITH (security_barrier='true') AS
 SELECT u.group_id,
    u.node_id,
    machine.instance AS source_id,
    u.id,
    to_timestamp(((u.occurred_at)::double precision / (1000)::double precision)) AS occurred_at,
    u.operation,
    u.caller,
    u.client,
    u.client_version,
    u.mash_version,
    u.caller_session,
    u.query,
    (u.parameters)::text AS parameters,
    u.outcome,
    u.error_kind,
    u.result_count,
    u.latency_ms
   FROM (mash.usage_events u
     JOIN mash.machines machine USING (group_id, node_id))
  WHERE ((u.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))) AND (u.node_id = ANY (( SELECT authorized_scope.nodes
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))::text[])));

CREATE VIEW mash_analytics_v1.usage_results WITH (security_barrier='true') AS
 SELECT u.group_id,
    u.node_id,
    u.source_id AS usage_source_id,
    u.id AS usage_id,
    (r.ordinality - 1) AS "position",
    holder.instance AS source_id,
    (r.value ->> 'node'::text) AS node,
    (r.value ->> 'chat'::text) AS chat_id,
    (r.value ->> 'message'::text) AS message_id,
    (r.value ->> 'record'::text) AS record_id,
    ((r.value ->> 'rank'::text))::bigint AS rank,
    (r.value ->> 'via'::text) AS via
   FROM (((mash_analytics_v1.usage u
     JOIN mash.usage_events e ON (((e.group_id = u.group_id) AND (e.node_id = u.node_id) AND (e.id = u.id))))
     CROSS JOIN LATERAL jsonb_array_elements(e.results) WITH ORDINALITY r(value, ordinality))
     LEFT JOIN mash.machines holder ON (((holder.group_id = u.group_id) AND (holder.node_id = (r.value ->> 'node'::text)))))
  WHERE (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones t
          WHERE ((t.group_id = u.group_id) AND (t.node_id = (r.value ->> 'node'::text)) AND (t.chat_id = (r.value ->> 'chat'::text))))));

GRANT SELECT ON TABLE mash_analytics_v1.usage TO mash_analytics_reader;

GRANT SELECT ON TABLE mash_analytics_v1.usage_results TO mash_analytics_reader;

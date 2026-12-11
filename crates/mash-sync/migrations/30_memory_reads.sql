-- Schema 30: the read signal for memory records, as two analytical views
-- over the usage log. `memory_reads` has a row each time a list, lookup or
-- recall named a live record, and `memory_misses` a row for each recall
-- that came back empty. It upgrades the previous schema in place and in one
-- transaction; no stored row changes and no table is added.
--
-- Neither view has the words a read asked with. A read is `asked` unless
-- Mash's own plugin hook made it for the agent, and its `tool` says how the
-- record reached the reader. The calling chat is the one whose ID, or whose
-- agent's session ID, the read named; its agent is that chat's, else the
-- name the calling program gave. Reads of a forgotten record, and reads and
-- misses made from a forgotten chat, are never shown.

-- Fence the previous release's writers: this build advertises schema 30.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog'
    AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '30' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- One row per answered read and live record it returned or named, scoped to
-- the authorized group and machines: both the machine that asked and the
-- machine that holds the record must be authorized. `opened` says the same
-- calling chat later looked the record up, or viewed a message one of its
-- revisions cites.
CREATE VIEW mash_analytics_v1.memory_reads WITH (security_barrier='true') AS
 SELECT u.group_id,
    u.node_id,
    asker.instance AS usage_source_id,
    u.id AS usage_id,
    holder.instance AS source_id,
    r.id AS record_id,
    r.node_id AS machine,
    to_timestamp(((u.occurred_at)::double precision / (1000)::double precision)) AS read_at,
        CASE
            WHEN (hook.injected AND (u.operation = 'recall_records'::text) AND (u.parameters ? 'file'::text)) THEN 'file_hint'::text
            WHEN (hook.injected AND (u.operation = 'recall_records'::text)) THEN 'session_start'::text
            WHEN (u.caller = ANY (ARRAY['dashboard'::text, 'desktop'::text])) THEN 'dashboard'::text
            WHEN (u.operation = 'recall_records'::text) THEN 'recall'::text
            ELSE u.operation
        END AS tool,
    (NOT hook.injected) AS asked,
    (EXISTS ( SELECT 1
           FROM mash.usage_events later
          WHERE ((later.group_id = u.group_id) AND (later.node_id = u.node_id) AND (later.caller_session = u.caller_session) AND (later.outcome = 'ok'::text) AND (ROW(later.occurred_at, later.id) > ROW(u.occurred_at, u.id)) AND (((later.operation = 'get_record'::text) AND (later.results @> jsonb_build_array(jsonb_build_object('node', r.node_id, 'record', r.id)))) OR ((later.operation = ANY (ARRAY['view'::text, 'read_chat'::text])) AND (EXISTS ( SELECT 1
                   FROM mash.record_evidence e
                  WHERE ((e.group_id = r.group_id) AND (e.node_id = r.node_id) AND (e.record_id = r.id) AND (later.results @> jsonb_build_array(jsonb_build_object('node', e.node_id, 'chat', e.chat_id, 'message', e.message_id))))))))))) AS opened,
    COALESCE(origin.agent,
        CASE
            WHEN (u.client !~~ 'mash-%'::text) THEN u.client
            ELSE NULL::text
        END) AS agent,
    origin.chat_id
   FROM ((((((mash.usage_events u
     CROSS JOIN mash_analytics_v1.authorized_scope() s(group_id, nodes))
     JOIN mash.machines asker ON (((asker.group_id = u.group_id) AND (asker.node_id = u.node_id))))
     CROSS JOIN LATERAL ( SELECT (COALESCE((u.caller = 'hook'::text), false) OR COALESCE((u.client ~ '^mash-.*-hook$'::text), false)) AS injected) hook)
     CROSS JOIN LATERAL ( SELECT DISTINCT (named.value ->> 'node'::text) AS node,
            (named.value ->> 'record'::text) AS record
           FROM jsonb_array_elements(u.results) named(value)
          WHERE (named.value ? 'record'::text)) reference)
     JOIN mash.records r ON (((r.group_id = u.group_id) AND (r.node_id = reference.node) AND (r.id = reference.record))))
     JOIN mash.machines holder ON (((holder.group_id = r.group_id) AND (holder.node_id = r.node_id))))
     LEFT JOIN LATERAL ( SELECT c.id AS chat_id,
            c.provider AS agent
           FROM mash.chats c
          WHERE ((c.group_id = u.group_id) AND (c.node_id = u.node_id) AND ((c.id = u.caller_session) OR (c.source_session = u.caller_session)))
          ORDER BY (c.id = u.caller_session) DESC, c.id
         LIMIT 1) origin ON (true)
  WHERE ((u.group_id = s.group_id) AND (u.node_id = ANY (s.nodes)) AND (r.node_id = ANY (s.nodes)) AND (u.outcome = 'ok'::text) AND (u.operation = ANY (ARRAY['recall_records'::text, 'list_records'::text, 'get_record'::text])) AND (NOT r.forgotten) AND (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones t
          WHERE ((t.group_id = u.group_id) AND (t.node_id = u.node_id) AND (t.chat_id = u.caller_session))))));

-- One row per recall that found nothing, by the machine that asked. The
-- scope is the one the recall named: its kind, and the repository or path,
-- which the log stored masked. `queried` says the recall carried words,
-- without showing them.
CREATE VIEW mash_analytics_v1.memory_misses WITH (security_barrier='true') AS
 SELECT u.group_id,
    u.node_id,
    asker.instance AS usage_source_id,
    u.id AS usage_id,
    to_timestamp(((u.occurred_at)::double precision / (1000)::double precision)) AS read_at,
        CASE
            WHEN (hook.injected AND (u.parameters ? 'file'::text)) THEN 'file_hint'::text
            WHEN hook.injected THEN 'session_start'::text
            WHEN (u.caller = ANY (ARRAY['dashboard'::text, 'desktop'::text])) THEN 'dashboard'::text
            ELSE 'recall'::text
        END AS tool,
    (NOT hook.injected) AS asked,
    (u.query IS NOT NULL) AS queried,
    (u.parameters #>> '{scope,kind}'::text[]) AS scope_kind,
    COALESCE((u.parameters #>> '{scope,identity}'::text[]), (u.parameters #>> '{scope,path}'::text[])) AS project,
    COALESCE(origin.agent,
        CASE
            WHEN (u.client !~~ 'mash-%'::text) THEN u.client
            ELSE NULL::text
        END) AS agent,
    origin.chat_id
   FROM ((((mash.usage_events u
     CROSS JOIN mash_analytics_v1.authorized_scope() s(group_id, nodes))
     JOIN mash.machines asker ON (((asker.group_id = u.group_id) AND (asker.node_id = u.node_id))))
     CROSS JOIN LATERAL ( SELECT (COALESCE((u.caller = 'hook'::text), false) OR COALESCE((u.client ~ '^mash-.*-hook$'::text), false)) AS injected) hook)
     LEFT JOIN LATERAL ( SELECT c.id AS chat_id,
            c.provider AS agent
           FROM mash.chats c
          WHERE ((c.group_id = u.group_id) AND (c.node_id = u.node_id) AND ((c.id = u.caller_session) OR (c.source_session = u.caller_session)))
          ORDER BY (c.id = u.caller_session) DESC, c.id
         LIMIT 1) origin ON (true))
  WHERE ((u.group_id = s.group_id) AND (u.node_id = ANY (s.nodes)) AND (u.operation = 'recall_records'::text) AND (u.outcome = 'ok'::text) AND (u.result_count = 0) AND (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones t
          WHERE ((t.group_id = u.group_id) AND (t.node_id = u.node_id) AND (t.chat_id = u.caller_session))))));

GRANT SELECT ON TABLE mash_analytics_v1.memory_reads TO mash_analytics_reader;

GRANT SELECT ON TABLE mash_analytics_v1.memory_misses TO mash_analytics_reader;

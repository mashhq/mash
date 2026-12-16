-- Working sessions, activity spans and program runs, derived from a chat's
-- messages in the chat's own write transaction, as turns, tool rows and
-- references are. No history or search row changes; chats written before
-- this schema are derived again by the service, one at a time, after it
-- starts (src/history/activity.rs), and until then read as missing.

-- Fence the previous release's writers: this build advertises schema 45.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '45' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- The version of each rule a chat's derived rows were made by; 0 is never.
ALTER TABLE mash.chats
    ADD COLUMN sessions_version integer NOT NULL DEFAULT 0,
    ADD COLUMN spans_version integer NOT NULL DEFAULT 0,
    ADD COLUMN programs_version integer NOT NULL DEFAULT 0;
CREATE INDEX chats_activity_pending ON mash.chats(group_id,node_id,id)
    WHERE sessions_version=0 OR spans_version=0 OR programs_version=0;

-- One row per working session: a run of the chat's dated messages with no
-- gap longer than 30 minutes. Times are Unix milliseconds.
CREATE TABLE mash.chat_sessions (
    group_id text NOT NULL,
    node_id text NOT NULL,
    chat_id text NOT NULL,
    id text NOT NULL,
    ordinal bigint NOT NULL CHECK (ordinal >= 1),
    started_at bigint NOT NULL,
    ended_at bigint NOT NULL,
    active_ms bigint NOT NULL CHECK (active_ms >= 0),
    busy_ms bigint NOT NULL CHECK (busy_ms >= 0),
    messages bigint NOT NULL CHECK (messages >= 1),
    turns bigint NOT NULL CHECK (turns >= 0),
    tool_calls bigint NOT NULL CHECK (tool_calls >= 0),
    CHECK (ended_at >= started_at),
    PRIMARY KEY (group_id,node_id,chat_id,id),
    FOREIGN KEY (group_id,node_id,chat_id) REFERENCES mash.chats(group_id,node_id,id) ON DELETE CASCADE
);
CREATE INDEX chat_sessions_started ON mash.chat_sessions(group_id,started_at);
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.chat_sessions
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

-- A chat's busy time without overlaps: each kind's intervals merged.
-- tool: a tool call was running; agent: the agent was answering a prompt;
-- person: the person was reading and writing the next prompt.
CREATE TABLE mash.chat_activity_spans (
    group_id text NOT NULL,
    node_id text NOT NULL,
    chat_id text NOT NULL,
    id text NOT NULL,
    kind text NOT NULL CHECK (kind IN ('tool','agent','person')),
    started_at bigint NOT NULL,
    ended_at bigint NOT NULL,
    items bigint NOT NULL CHECK (items >= 1),
    CHECK (ended_at > started_at),
    PRIMARY KEY (group_id,node_id,chat_id,id),
    FOREIGN KEY (group_id,node_id,chat_id) REFERENCES mash.chats(group_id,node_id,id) ON DELETE CASCADE
);
CREATE INDEX chat_activity_spans_started ON mash.chat_activity_spans(group_id,started_at);
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.chat_activity_spans
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

-- The program a shell call ran, read from its arguments, and the exit
-- status its result recorded. program_status is named or unclassified for
-- a shell call and null for any other tool.
ALTER TABLE mash.tool_activity
    ADD COLUMN program text,
    ADD COLUMN program_status text CHECK (program_status IN ('named','unclassified')),
    ADD COLUMN exit_status integer;

CREATE VIEW mash_analytics_v1.chat_sessions WITH (security_barrier=true) AS
SELECT s.group_id,s.node_id,machine.instance AS source_id,s.chat_id,s.id,s.ordinal,
       to_timestamp(s.started_at::double precision/1000) AS started_at,
       to_timestamp(s.ended_at::double precision/1000) AS ended_at,
       s.started_at AS started_at_ms,s.active_ms,s.busy_ms,s.messages,s.turns,s.tool_calls
FROM mash.chat_sessions s JOIN mash.machines machine USING(group_id,node_id)
WHERE s.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND s.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones forgotten
                  WHERE (forgotten.group_id,forgotten.node_id,forgotten.chat_id)=(s.group_id,s.node_id,s.chat_id));
GRANT SELECT ON mash_analytics_v1.chat_sessions TO mash_analytics_reader;

CREATE VIEW mash_analytics_v1.activity_spans WITH (security_barrier=true) AS
SELECT a.group_id,a.node_id,machine.instance AS source_id,a.chat_id,a.id,a.kind,
       to_timestamp(a.started_at::double precision/1000) AS started_at,
       to_timestamp(a.ended_at::double precision/1000) AS ended_at,
       a.started_at AS started_at_ms,a.ended_at-a.started_at AS duration_ms,a.items
FROM mash.chat_activity_spans a JOIN mash.machines machine USING(group_id,node_id)
WHERE a.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND a.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones forgotten
                  WHERE (forgotten.group_id,forgotten.node_id,forgotten.chat_id)=(a.group_id,a.node_id,a.chat_id));
GRANT SELECT ON mash_analytics_v1.activity_spans TO mash_analytics_reader;

-- Released columns stay as they are; the program fields are appended.
CREATE OR REPLACE VIEW mash_analytics_v1.tool_calls WITH (security_barrier='true') AS
 SELECT t.group_id,
    t.node_id,
    machine.instance AS source_id,
    t.id,
    t.chat_id,
    t.turn_id,
    t.call_id,
    t.tool_name,
    t.tool_kind,
    t.call_message_id,
    t.result_message_id,
    t.status,
    t.duration_ms,
    to_timestamp(((t.started_at)::double precision / (1000)::double precision)) AS started_at,
    to_timestamp(((t.completed_at)::double precision / (1000)::double precision)) AS completed_at,
    t.duration_source,
    t.duration_message_id,
    t.pairing_status,
    t.duration_status,
    t.call_execution,
    t.result_execution,
    t.call_created_at,
    t.call_turn_id,
    t.result_created_at,
    t.result_turn_id,
    t.program,
    t.program_status,
    t.exit_status
   FROM (mash.tool_activity t
     JOIN mash.machines machine USING (group_id, node_id))
  WHERE ((t.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))) AND (t.node_id = ANY (( SELECT authorized_scope.nodes
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))::text[])) AND (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones forgotten
          WHERE ((forgotten.group_id = t.group_id) AND (forgotten.node_id = t.node_id) AND (forgotten.chat_id = t.chat_id))))));

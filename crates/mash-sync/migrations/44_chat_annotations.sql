-- Schema 44: annotations, the facts a model wrote about a chat when the
-- person asked (goal, outcome, friction and choices, each citing a message),
-- and the runs that wrote them. They are a derived cache written by the
-- service after an estimate the person confirmed, never exported and never
-- part of a chat's write: an annotation keeps the fingerprint of the chat it
-- was written for and reads as stale once the chat changes. Like chapter
-- names they refer to the machine, not the chat row, because writing a chat
-- replaces its row: forgetting the chat, or the chat losing its last source,
-- deletes them explicitly, and removing the machine deletes them with it. A
-- new prompt or model is a new version, kept beside the old one. It upgrades
-- the previous schema in place and in one transaction.
--
-- No stored row changes and no search view is invalidated. The analytical
-- reader is granted the three views, which apply scope and tombstones.

CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '44' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

CREATE TABLE mash.annotation_runs (
    group_id text NOT NULL,
    id text NOT NULL CHECK (char_length(id) BETWEEN 1 AND 64),
    -- The machine whose credential asked for the run.
    node_id text NOT NULL,
    annotator text NOT NULL CHECK (annotator IN ('chat_facets')),
    annotator_version integer NOT NULL CHECK (annotator_version > 0),
    prompt_digest text NOT NULL CHECK (char_length(prompt_digest) = 64),
    model text NOT NULL CHECK (char_length(model) BETWEEN 1 AND 200),
    -- The model service's host; never its address with a key or path.
    service text NOT NULL CHECK (char_length(service) BETWEEN 1 AND 253),
    requested_by text NOT NULL CHECK (requested_by IN ('person','agent','schedule')),
    -- The selection: period, projects, agents, machines and named chats.
    scope jsonb NOT NULL,
    state text NOT NULL CHECK (state IN ('running','finished','cancelled','stopped','interrupted')),
    message text CHECK (message IS NULL OR char_length(message) BETWEEN 1 AND 1000),
    chats_planned bigint NOT NULL CHECK (chats_planned >= 0),
    chats_done bigint NOT NULL DEFAULT 0 CHECK (chats_done >= 0),
    chats_failed bigint NOT NULL DEFAULT 0 CHECK (chats_failed >= 0),
    chats_excluded bigint NOT NULL DEFAULT 0 CHECK (chats_excluded >= 0),
    estimated_input_tokens bigint NOT NULL CHECK (estimated_input_tokens >= 0),
    estimated_output_tokens bigint NOT NULL CHECK (estimated_output_tokens >= 0),
    estimated_cost_usd double precision CHECK (estimated_cost_usd >= 0),
    input_tokens bigint NOT NULL DEFAULT 0 CHECK (input_tokens >= 0),
    output_tokens bigint NOT NULL DEFAULT 0 CHECK (output_tokens >= 0),
    cost_usd double precision CHECK (cost_usd >= 0),
    started_at bigint NOT NULL,
    finished_at bigint,
    PRIMARY KEY (group_id,id),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines(group_id,node_id) ON DELETE CASCADE
);
-- One run at a time in a group.
CREATE UNIQUE INDEX annotation_runs_running ON mash.annotation_runs(group_id) WHERE state='running';
CREATE INDEX annotation_runs_started ON mash.annotation_runs(group_id,started_at);

CREATE TABLE mash.chat_annotations (
    group_id text NOT NULL,
    node_id text NOT NULL,
    chat_id text NOT NULL,
    annotator text NOT NULL CHECK (annotator IN ('chat_facets')),
    annotator_version integer NOT NULL CHECK (annotator_version > 0),
    model text NOT NULL CHECK (char_length(model) BETWEEN 1 AND 200),
    -- The chat's fingerprint when its dialogue was read.
    input_digest text NOT NULL CHECK (char_length(input_digest) BETWEEN 1 AND 128),
    prompt_digest text NOT NULL CHECK (char_length(prompt_digest) = 64),
    status text NOT NULL CHECK (status IN ('ok','failed','excluded')),
    reason text CHECK (reason IS NULL OR char_length(reason) BETWEEN 1 AND 1000),
    -- Who wrote it: the configured model service, a person's agent, or the person.
    source text NOT NULL DEFAULT 'model' CHECK (source IN ('model','agent','person')),
    run_id text,
    input_tokens bigint CHECK (input_tokens >= 0),
    output_tokens bigint CHECK (output_tokens >= 0),
    written_at bigint NOT NULL,
    PRIMARY KEY (group_id,node_id,chat_id,annotator,annotator_version,model,input_digest),
    CHECK ((status = 'ok') = (reason IS NULL)),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines(group_id,node_id) ON DELETE CASCADE
);
CREATE INDEX chat_annotations_latest
    ON mash.chat_annotations(group_id,node_id,chat_id,annotator,written_at DESC);

CREATE TABLE mash.chat_annotation_facts (
    group_id text NOT NULL,
    node_id text NOT NULL,
    chat_id text NOT NULL,
    annotator text NOT NULL,
    annotator_version integer NOT NULL,
    model text NOT NULL,
    input_digest text NOT NULL,
    ordinal integer NOT NULL CHECK (ordinal BETWEEN 0 AND 31),
    facet text NOT NULL CHECK (facet IN ('goal','outcome','friction','choice')),
    value text,
    subject text CHECK (subject IS NULL OR char_length(subject) BETWEEN 1 AND 100),
    statement text NOT NULL CHECK (char_length(statement) BETWEEN 1 AND 500),
    -- The cited message and the words of it that show the claim.
    message_id text NOT NULL,
    quote text NOT NULL CHECK (char_length(quote) BETWEEN 1 AND 200),
    PRIMARY KEY (group_id,node_id,chat_id,annotator,annotator_version,model,input_digest,ordinal),
    CHECK (CASE facet
        WHEN 'goal' THEN value IN ('build_feature','fix_bug','refactor','investigate','review','test',
                                   'document','deploy_release','configure_tooling','research',
                                   'plan_design','analyze_data','other') AND subject IS NULL
        WHEN 'outcome' THEN value IN ('done','partly','abandoned','blocked','unclear') AND subject IS NULL
        WHEN 'friction' THEN value IS NULL AND subject IS NULL
        ELSE value IN ('design','technology','process') AND subject IS NOT NULL END),
    FOREIGN KEY (group_id,node_id,chat_id,annotator,annotator_version,model,input_digest)
        REFERENCES mash.chat_annotations(group_id,node_id,chat_id,annotator,annotator_version,model,input_digest)
        ON DELETE CASCADE
);

CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.annotation_runs
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.chat_annotations
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.chat_annotation_facts
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

-- Every annotation of a chat in scope, with how it stands now: current while
-- the chat keeps the fingerprint it was written for, stale after, or failed
-- or excluded as written. latest marks the one most recently written for the
-- chat by its annotator, whatever its version: measures read those.
CREATE VIEW mash_analytics_v1.annotations WITH (security_barrier=true) AS
SELECT a.group_id,a.node_id,m.instance AS source_id,a.chat_id,a.annotator,a.annotator_version,
       a.model,a.input_digest,
       CASE WHEN a.input_digest IS DISTINCT FROM c.fingerprint THEN 'stale'
            WHEN a.status = 'ok' THEN 'current'
            ELSE a.status END AS state,
       row_number() OVER (PARTITION BY a.group_id,a.node_id,a.chat_id,a.annotator
                          ORDER BY a.written_at DESC,a.annotator_version DESC,a.model,a.input_digest) = 1
           AS latest,
       a.source,a.reason,a.run_id,to_timestamp(a.written_at/1000.0) AS written_at,
       (SELECT f.value FROM mash.chat_annotation_facts f
         WHERE (f.group_id,f.node_id,f.chat_id,f.annotator,f.annotator_version,f.model,f.input_digest)
             = (a.group_id,a.node_id,a.chat_id,a.annotator,a.annotator_version,a.model,a.input_digest)
           AND f.facet = 'goal' ORDER BY f.ordinal LIMIT 1) AS goal,
       (SELECT f.value FROM mash.chat_annotation_facts f
         WHERE (f.group_id,f.node_id,f.chat_id,f.annotator,f.annotator_version,f.model,f.input_digest)
             = (a.group_id,a.node_id,a.chat_id,a.annotator,a.annotator_version,a.model,a.input_digest)
           AND f.facet = 'outcome' ORDER BY f.ordinal LIMIT 1) AS outcome,
       (SELECT count(*) FROM mash.chat_annotation_facts f
         WHERE (f.group_id,f.node_id,f.chat_id,f.annotator,f.annotator_version,f.model,f.input_digest)
             = (a.group_id,a.node_id,a.chat_id,a.annotator,a.annotator_version,a.model,a.input_digest)
           AND f.facet = 'friction') AS friction_count,
       (SELECT count(*) FROM mash.chat_annotation_facts f
         WHERE (f.group_id,f.node_id,f.chat_id,f.annotator,f.annotator_version,f.model,f.input_digest)
             = (a.group_id,a.node_id,a.chat_id,a.annotator,a.annotator_version,a.model,a.input_digest)
           AND f.facet = 'choice') AS choice_count,
       a.input_tokens,a.output_tokens
FROM mash.chat_annotations a
JOIN mash.machines m USING (group_id,node_id)
JOIN mash.chats c ON (c.group_id,c.node_id,c.id) = (a.group_id,a.node_id,a.chat_id)
WHERE a.group_id = (SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND a.node_id = ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                  WHERE (t.group_id,t.node_id,t.chat_id) = (a.group_id,a.node_id,a.chat_id));

-- One row per claim, with the state of the annotation that makes it.
CREATE VIEW mash_analytics_v1.annotation_facts WITH (security_barrier=true) AS
SELECT f.group_id,f.node_id,a.source_id,f.chat_id,f.annotator,f.annotator_version,f.model,
       a.state,a.latest,a.written_at,f.ordinal,f.facet,f.value,f.subject,f.statement,f.message_id,
       f.quote
FROM mash.chat_annotation_facts f
JOIN mash_analytics_v1.annotations a
  ON (a.group_id,a.node_id,a.chat_id,a.annotator,a.annotator_version,a.model,a.input_digest)
   = (f.group_id,f.node_id,f.chat_id,f.annotator,f.annotator_version,f.model,f.input_digest);

-- The runs the group's machines asked for, with what each planned and spent.
CREATE VIEW mash_analytics_v1.annotation_runs WITH (security_barrier=true) AS
SELECT r.group_id,r.node_id,m.instance AS source_id,r.id,r.annotator,r.annotator_version,
       r.model,r.service,r.requested_by,r.state,
       to_timestamp(r.started_at/1000.0) AS started_at,
       to_timestamp(r.finished_at/1000.0) AS finished_at,
       r.chats_planned,r.chats_done,r.chats_failed,r.chats_excluded,
       r.estimated_input_tokens,r.estimated_output_tokens,r.estimated_cost_usd,
       r.input_tokens,r.output_tokens,r.cost_usd
FROM mash.annotation_runs r
JOIN mash.machines m USING (group_id,node_id)
WHERE r.group_id = (SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND r.node_id = ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[]);

GRANT SELECT ON mash_analytics_v1.annotations TO mash_analytics_reader;
GRANT SELECT ON mash_analytics_v1.annotation_facts TO mash_analytics_reader;
GRANT SELECT ON mash_analytics_v1.annotation_runs TO mash_analytics_reader;

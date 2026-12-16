-- Schema 52: background annotation, the service keeping a group's chapter
-- notes and chat annotations current as chats go quiet, for a group whose
-- configuration opted in with spend limits.
--
-- background_annotation keeps, per group, what the person decided: the
-- version (annotator version, model and prompt) they approved after its
-- estimate, and whether the work is paused, by them or by the service after
-- a failure every request would meet. annotation_exclusions are the
-- projects, agents and chats the person left out: nothing of theirs is
-- sent, and coverage reads them as excluded. annotation_inflight marks a
-- chat while its requests are being sent in the background, so a chat the
-- service stopped in the middle of is recorded as failed rather than sent
-- again by itself. All three are service state, never exported; a chat's
-- exclusion and mark go when it is forgotten.
--
-- A run also records what it spent as the service reported it: its
-- requests, the reasoning tokens among its output, the amount the service
-- said it charged for the requests that reported one, and whether any of
-- its cost is an estimate from listed prices instead (earlier runs' costs
-- were all estimates); and whether it stopped at the estimate the person
-- approved, plus the group's margin, because replies ran longer.
--
-- No stored row changes and no search view is invalidated. Coverage keeps
-- its columns: an annotation field a chat lacks reads excluded when the
-- person left the chat out.

CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '52' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

CREATE TABLE mash.background_annotation (
    group_id text PRIMARY KEY,
    paused boolean NOT NULL DEFAULT false,
    -- Who paused it: the person, or the service after a failure every
    -- request would meet (a refused key, no credit, a rate limit).
    paused_by text CHECK (paused_by IN ('person','service')),
    paused_reason text CHECK (paused_reason IS NULL OR char_length(paused_reason) BETWEEN 1 AND 1000),
    paused_at bigint,
    -- The version the person approved after its estimate; the work runs
    -- only while the service's is the same.
    approved_version integer CHECK (approved_version > 0),
    approved_model text CHECK (approved_model IS NULL OR char_length(approved_model) BETWEEN 1 AND 200),
    approved_prompt text CHECK (approved_prompt IS NULL OR char_length(approved_prompt) = 64),
    approved_at bigint,
    updated_at bigint NOT NULL,
    CHECK (paused = (paused_by IS NOT NULL) AND paused = (paused_at IS NOT NULL)),
    CHECK ((approved_version IS NULL) = (approved_model IS NULL)
       AND (approved_version IS NULL) = (approved_prompt IS NULL)
       AND (approved_version IS NULL) = (approved_at IS NULL))
);

CREATE TABLE mash.annotation_exclusions (
    group_id text NOT NULL,
    kind text NOT NULL CHECK (kind IN ('project','agent','chat')),
    -- The machine that holds an excluded chat; empty for a project or agent.
    node_id text NOT NULL DEFAULT '',
    -- A project's key, an agent's name or a chat's ID.
    value text NOT NULL CHECK (char_length(value) BETWEEN 1 AND 4096),
    created_at bigint NOT NULL,
    PRIMARY KEY (group_id,kind,node_id,value),
    CHECK ((kind = 'chat') = (node_id <> ''))
);

CREATE TABLE mash.annotation_inflight (
    group_id text NOT NULL,
    node_id text NOT NULL,
    chat_id text NOT NULL,
    -- The chat's content, version and run it was being sent for.
    fingerprint text NOT NULL,
    annotator_version integer NOT NULL CHECK (annotator_version > 0),
    model text NOT NULL CHECK (char_length(model) BETWEEN 1 AND 200),
    prompt_digest text NOT NULL CHECK (char_length(prompt_digest) = 64),
    run_id text NOT NULL,
    started_at bigint NOT NULL,
    PRIMARY KEY (group_id,node_id,chat_id),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines(group_id,node_id) ON DELETE CASCADE
);

ALTER TABLE mash.annotation_runs
    ADD COLUMN requests bigint NOT NULL DEFAULT 0 CHECK (requests >= 0),
    ADD COLUMN reasoning_tokens bigint NOT NULL DEFAULT 0 CHECK (reasoning_tokens >= 0),
    ADD COLUMN charged_cost_usd double precision CHECK (charged_cost_usd >= 0),
    ADD COLUMN cost_estimated boolean NOT NULL DEFAULT true,
    ADD COLUMN over_estimate boolean NOT NULL DEFAULT false;

CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.background_annotation
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.annotation_exclusions
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.annotation_inflight
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

-- Whether the person left a chat out of annotation: the chat itself, its
-- agent, or its project (its address, else its main checkout's or its own
-- folder, resolved as the chats view resolves it). The coverage view calls
-- it for the analytical reader, who may read neither table, so it runs as
-- its owner; it answers one boolean for the chat it is given, and the
-- reader, without the schema, cannot name it.
CREATE FUNCTION mash.annotation_excluded(g text, n text, chat text, agent text,
                                         repository bytea, main_project bytea, folder bytea)
    RETURNS boolean LANGUAGE sql STABLE SECURITY DEFINER SET search_path TO 'pg_catalog' AS $$
SELECT EXISTS (
    SELECT 1 FROM mash.annotation_exclusions e
    WHERE e.group_id = g
      AND ((e.kind = 'chat' AND e.node_id = n AND e.value = chat)
        OR (e.kind = 'agent' AND e.value = agent)
        OR (e.kind = 'project' AND e.value = coalesce(
              (SELECT l.project_key FROM mash.project_lookup l
                WHERE l.group_id = g AND l.node_id = n AND l.kind = 'repository'
                  AND l.value_hash = sha256(repository) AND l.value = repository),
              (SELECT l.project_key FROM mash.project_lookup l
                WHERE l.group_id = g AND l.node_id = n AND l.kind = 'folder'
                  AND l.value_hash = sha256(main_project) AND l.value = main_project),
              (SELECT l.project_key FROM mash.project_lookup l
                WHERE l.group_id = g AND l.node_id = n AND l.kind = 'folder'
                  AND l.value_hash = sha256(folder) AND l.value = folder)))))
$$;

-- As schema 51, but an annotation field (annotations, chapter_notes,
-- topics) that is missing or stale reads excluded for a chat the person
-- left out of annotation.
CREATE OR REPLACE VIEW mash_analytics_v1.coverage WITH (security_barrier=true) AS
SELECT c.group_id,c.node_id,machine.instance AS source_id,c.id AS chat_id,f.field,
       CASE WHEN f.version=0 THEN 'missing' WHEN f.version<d.version THEN 'stale' ELSE 'current' END AS state,
       f.version,d.version AS current_version
FROM mash.chats c
JOIN mash.machines machine USING(group_id,node_id)
CROSS JOIN LATERAL (VALUES ('sessions',c.sessions_version),('activity_spans',c.spans_version),
                           ('programs',c.programs_version),('references',c.references_version)) f(field,version)
JOIN mash.derivation_versions d ON d.name=f.field
WHERE c.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND c.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones forgotten
                  WHERE (forgotten.group_id,forgotten.node_id,forgotten.chat_id)=(c.group_id,c.node_id,c.id))
UNION ALL
SELECT c.group_id,c.node_id,machine.instance AS source_id,c.id AS chat_id,f.field,
       CASE WHEN f.state IN ('missing','stale') AND ex.excluded THEN 'excluded' ELSE f.state END AS state,
       f.version,2 AS current_version
FROM mash.chats c
JOIN mash.machines machine USING(group_id,node_id)
CROSS JOIN LATERAL (SELECT mash.annotation_excluded(c.group_id,c.node_id,c.id,c.provider,c.repository,
                                                    c.main_project,c.project) AS excluded) ex
LEFT JOIN LATERAL (SELECT x.input_digest,x.status,x.annotator_version,x.annotator,x.model,x.source,
                          EXISTS (SELECT 1 FROM mash.chat_annotation_facts t
                                  WHERE (t.group_id,t.node_id,t.chat_id,t.annotator,t.annotator_version,
                                         t.model,t.input_digest,t.source)
                                      = (x.group_id,x.node_id,x.chat_id,x.annotator,x.annotator_version,
                                         x.model,x.input_digest,x.source)
                                    AND t.facet='topic') AS topics
                   FROM mash.chat_annotations x
                   WHERE (x.group_id,x.node_id,x.chat_id)=(c.group_id,c.node_id,c.id)
                     AND x.annotator='chat_facets'
                   ORDER BY (x.source='person' AND x.input_digest IS NOT DISTINCT FROM c.fingerprint) DESC,
                            x.written_at DESC,x.annotator_version DESC,x.model,x.input_digest,x.source DESC
                   LIMIT 1) a ON true
LEFT JOIN LATERAL (SELECT bool_or(n.status='failed') AS failed,max(n.last_ordinal) AS reached,
                          max(n.annotator_version) AS version
                   FROM mash.chapter_notes n
                   WHERE (n.group_id,n.node_id,n.chat_id)=(c.group_id,c.node_id,c.id)) n ON true
CROSS JOIN LATERAL (VALUES
    ('annotations',
     CASE WHEN a.status IS NULL THEN 'missing'
          WHEN a.input_digest IS DISTINCT FROM c.fingerprint THEN 'stale'
          WHEN a.status<>'ok' THEN a.status
          WHEN a.annotator_version<2 THEN 'stale'
          ELSE 'current' END,
     coalesce(a.annotator_version,0)),
    ('chapter_notes',
     CASE WHEN n.version IS NULL THEN 'missing'
          WHEN n.failed THEN 'failed'
          WHEN n.reached < (SELECT max(m.ordinal) FROM mash.messages m
                            WHERE (m.group_id,m.node_id,m.chat_id)=(c.group_id,c.node_id,c.id)) THEN 'stale'
          ELSE 'current' END,
     coalesce(n.version,0)),
    ('topics',
     CASE WHEN NOT coalesce(a.topics,false) THEN 'missing'
          WHEN a.input_digest IS DISTINCT FROM c.fingerprint THEN 'stale'
          ELSE 'current' END,
     CASE WHEN coalesce(a.topics,false) THEN a.annotator_version ELSE 0 END)
) f(field,state,version)
WHERE c.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND c.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones forgotten
                  WHERE (forgotten.group_id,forgotten.node_id,forgotten.chat_id)=(c.group_id,c.node_id,c.id));

-- Schema 35: SQL project resolution and message ancestry. Derived lookup rows
-- are rebuilt by the service with the Rust normalizer; history stays unchanged.
-- No search data or vectors are invalidated.

-- Fence the previous release's writers first, as every schema does.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog'
    AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '35' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

CREATE TABLE mash.project_lookup (
    group_id text NOT NULL,
    node_id text NOT NULL,
    kind text NOT NULL CHECK (kind IN ('repository','folder')),
    value bytea NOT NULL,
    value_hash bytea GENERATED ALWAYS AS (sha256(value)) STORED,
    scope bytea NOT NULL,
    scope_hash bytea GENERATED ALWAYS AS (sha256(scope)) STORED,
    project_key text NOT NULL,
    project_name text NOT NULL,
    version integer NOT NULL,
    PRIMARY KEY (group_id,node_id,kind,value_hash),
    UNIQUE (group_id,node_id,scope_hash)
);
-- Raw folders can exceed the B-tree key limit. The fixed-size hash avoids
-- that limit; the node prefix also bounds scope joins to its distinct places.
-- Joining on the unique hashes also lets PostgreSQL drop unused project
-- joins from analytical counts. Compare the bytes as well in every view.
-- Private raw values are never granted to the analytical reader. Node-scoped
-- copies of repository values allow machine deletion without retaining them.
-- Older project/usage writers do not maintain the lookup. Fence those paths
-- too, including an alias-only change that never updates a machine row.
CREATE TRIGGER current_writer BEFORE INSERT OR DELETE OR UPDATE OR TRUNCATE ON mash.projects
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
CREATE TRIGGER current_writer BEFORE INSERT OR DELETE OR UPDATE OR TRUNCATE ON mash.project_aliases
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
CREATE TRIGGER current_writer BEFORE INSERT OR DELETE OR UPDATE OR TRUNCATE ON mash.project_lookup
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
CREATE TRIGGER current_writer BEFORE INSERT OR DELETE OR UPDATE OR TRUNCATE ON mash.usage_events
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
CREATE FUNCTION mash.remove_project_lookup() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    DELETE FROM mash.project_lookup WHERE group_id=OLD.group_id AND node_id=OLD.node_id;
    RETURN OLD;
END
$$;
CREATE TRIGGER remove_project_lookup AFTER DELETE ON mash.machines
    FOR EACH ROW EXECUTE FUNCTION mash.remove_project_lookup();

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
    c.started_via,
    coalesce(repo.project_key, main.project_key, folder.project_key) AS project_key,
    coalesce(repo.project_name, main.project_name, folder.project_name) AS project_name
   FROM (mash.chats c
     JOIN mash.machines m USING (group_id, node_id))
   LEFT JOIN mash.project_lookup repo ON repo.group_id=c.group_id AND repo.node_id=c.node_id
     AND repo.kind='repository' AND repo.value_hash=sha256(c.repository) AND repo.value=c.repository
   LEFT JOIN mash.project_lookup main ON main.group_id=c.group_id AND main.node_id=c.node_id
     AND main.kind='folder' AND main.value_hash=sha256(c.main_project) AND main.value=c.main_project
   LEFT JOIN mash.project_lookup folder ON folder.group_id=c.group_id AND folder.node_id=c.node_id
     AND folder.kind='folder' AND folder.value_hash=sha256(c.project) AND folder.value=c.project
  WHERE ((c.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))) AND (c.node_id = ANY (( SELECT authorized_scope.nodes
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))::text[])) AND (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones t
          WHERE ((t.group_id = c.group_id) AND (t.node_id = c.node_id) AND (t.chat_id = c.id))))));

CREATE OR REPLACE VIEW mash_analytics_v1.memory_records WITH (security_barrier='true') AS
 SELECT r.group_id,
    r.node_id,
    machine.instance AS source_id,
    r.id,
    r.kind,
    r.display_scope AS scope,
    r.revision,
    (v.display_body ->> 'statement'::text) AS body,
    to_timestamp(((v.recorded_at)::double precision / (1000)::double precision)) AS recorded_at,
    (r.analytical_nul OR v.analytical_nul) AS analytical_nul,
    (v.display_body #>> '{details,state}'::text[]) AS state,
    (v.display_body ->> 'review'::text) AS review,
        CASE
            WHEN (r.kind = 'decision'::text) THEN COALESCE((v.display_body #>> '{details,decided_by}'::text[]), 'user'::text)
            ELSE NULL::text
        END AS decided_by,
    ((r.display_scope)::jsonb ->> 'kind'::text) AS scope_kind,
    COALESCE(((r.display_scope)::jsonb ->> 'identity'::text), ((r.display_scope)::jsonb ->> 'path'::text)) AS project,
    (v.display_body ->> 'rationale'::text) AS rationale,
    to_timestamp((((v.display_body ->> 'effective_at'::text))::double precision / (1000)::double precision)) AS effective_at,
    to_timestamp(((
        CASE (v.display_body #>> '{details,state}'::text[])
            WHEN 'superseded'::text THEN COALESCE(successor.started, ended.since)
            WHEN 'withdrawn'::text THEN ended.since
            ELSE NULL::bigint
        END)::double precision / (1000)::double precision)) AS ended_at,
    to_timestamp(((first.recorded_at)::double precision / (1000)::double precision)) AS first_saved_at,
    (NOT (EXISTS ( SELECT 1
           FROM (mash.record_evidence e
             LEFT JOIN mash.message_details m ON (((m.group_id = e.group_id) AND (m.node_id = e.node_id) AND (m.chat_id = e.chat_id) AND (m.id = e.message_id))))
          WHERE (((e.group_id = r.group_id) AND (e.node_id = r.node_id) AND (e.record_id = r.id) AND (e.revision = r.revision)) AND ((m.id IS NULL) OR (m.content_fingerprint <> e.fingerprint) OR (m.content IS NULL) OR (POSITION((e.quote) IN (m.content)) = 0) OR ((e.source_role IS NOT NULL) AND (m.role <> e.source_role)) OR (EXISTS ( SELECT 1
                   FROM mash.tombstones t
                  WHERE ((t.group_id = e.group_id) AND (t.node_id = e.node_id) AND (t.chat_id = e.chat_id))))))))) AS evidence_current,
    (EXISTS ( SELECT 1
           FROM (((mash.record_links l
             JOIN mash.records a ON (((a.group_id = l.group_id) AND (a.node_id = l.node_id) AND (a.id = l.source_id))))
             JOIN mash.records b ON (((b.group_id = l.group_id) AND (b.node_id = l.node_id) AND (b.id = l.target_id))))
             JOIN mash.record_revisions av ON (((av.group_id = a.group_id) AND (av.node_id = a.node_id) AND (av.record_id = a.id) AND (av.revision = a.revision))))
             JOIN mash.record_revisions bv ON (((bv.group_id = b.group_id) AND (bv.node_id = b.node_id) AND (bv.record_id = b.id) AND (bv.revision = b.revision)))
          WHERE ((l.group_id = r.group_id) AND (l.node_id = r.node_id) AND (l.relation = 'contradicts'::text) AND ((a.id = r.id) OR (b.id = r.id)) AND (NOT a.forgotten) AND (NOT b.forgotten) AND ((av.display_body ->> 'review'::text) = 'established'::text) AND ((bv.display_body ->> 'review'::text) = 'established'::text) AND ((av.display_body #>> '{details,state}'::text[]) = ANY (ARRAY['accepted'::text, 'active'::text])) AND ((bv.display_body #>> '{details,state}'::text[]) = ANY (ARRAY['accepted'::text, 'active'::text])) AND (COALESCE(((av.display_body ->> 'effective_at'::text))::bigint, (0)::bigint) <= ((EXTRACT(epoch FROM now()) * (1000)::numeric))::bigint) AND (COALESCE(((bv.display_body ->> 'effective_at'::text))::bigint, (0)::bigint) <= ((EXTRACT(epoch FROM now()) * (1000)::numeric))::bigint)))) AS conflicted,
    origin.chat_id,
    origin.agent,
    r.node_id AS machine,
    ( SELECT d.action
           FROM mash.record_reviews d
          WHERE ((d.group_id = r.group_id) AND (d.node_id = r.node_id) AND (d.record_id = r.id) AND (d.revision = r.revision))
          ORDER BY d.reviewed_at DESC, d.action
         LIMIT 1) AS review_action,
    ( SELECT to_timestamp(((d.reviewed_at)::double precision / (1000)::double precision))
           FROM mash.record_reviews d
          WHERE ((d.group_id = r.group_id) AND (d.node_id = r.node_id) AND (d.record_id = r.id) AND (d.revision = r.revision))
          ORDER BY d.reviewed_at DESC, d.action
         LIMIT 1) AS reviewed_at,
        CASE
            WHEN (EXISTS ( SELECT 1
           FROM mash.record_reviews d
          WHERE ((d.group_id = r.group_id) AND (d.node_id = r.node_id) AND (d.record_id = r.id) AND (d.revision = r.revision) AND (d.action = 'withdraw'::text)))) THEN 'withdrawn'::text
            ELSE (v.display_body #>> '{details,state}'::text[])
        END AS effective_state,
        CASE
            WHEN (EXISTS ( SELECT 1
           FROM mash.record_reviews d
          WHERE ((d.group_id = r.group_id) AND (d.node_id = r.node_id) AND (d.record_id = r.id) AND (d.revision = r.revision) AND (d.action = 'keep'::text)))) THEN 'established'::text
            ELSE (v.display_body ->> 'review'::text)
        END AS effective_review,
    project.project_key,
    project.project_name
   FROM (((((((mash.records r
     JOIN mash.machines machine USING (group_id, node_id))
     JOIN mash.record_revisions v ON (((v.group_id = r.group_id) AND (v.node_id = r.node_id) AND (v.record_id = r.id) AND (v.revision = r.revision))))
     JOIN mash.record_revisions first ON (((first.group_id = r.group_id) AND (first.node_id = r.node_id) AND (first.record_id = r.id) AND (first.revision = 1))))
     CROSS JOIN mash_analytics_v1.authorized_scope() s(group_id, nodes))
     LEFT JOIN LATERAL ( SELECT e.chat_id,
            c.provider AS agent
           FROM (mash.record_evidence e
             LEFT JOIN mash.chats c ON (((c.group_id = e.group_id) AND (c.node_id = e.node_id) AND (c.id = e.chat_id))))
          WHERE ((e.group_id = r.group_id) AND (e.node_id = r.node_id) AND (e.record_id = r.id) AND (e.revision = 1))
          ORDER BY (e.purpose IS DISTINCT FROM 'endorsement'::text), e."position"
         LIMIT 1) origin ON (true))
     -- A superseded record ended when its successor took effect, else when
     -- the successor was saved.
     LEFT JOIN LATERAL ( SELECT COALESCE(((sv.display_body ->> 'effective_at'::text))::bigint, sv.recorded_at) AS started
           FROM (mash.record_links sl
             JOIN mash.record_revisions sv ON (((sv.group_id = sl.group_id) AND (sv.node_id = sl.node_id) AND (sv.record_id = sl.source_id) AND (sv.revision = 1))))
          WHERE ((sl.group_id = r.group_id) AND (sl.node_id = r.node_id) AND (sl.target_id = r.id) AND (sl.relation = 'supersedes'::text))) successor ON (true))
     -- The revision that began the record's current state, for a record
     -- withdrawn, or superseded by a successor since forgotten.
     LEFT JOIN LATERAL ( SELECT min(w.recorded_at) AS since
           FROM mash.record_revisions w
          WHERE ((w.group_id = r.group_id) AND (w.node_id = r.node_id) AND (w.record_id = r.id) AND (w.revision > COALESCE(( SELECT max(x.revision) AS max
                   FROM mash.record_revisions x
                  WHERE ((x.group_id = r.group_id) AND (x.node_id = r.node_id) AND (x.record_id = r.id) AND ((x.display_body #>> '{details,state}'::text[]) IS DISTINCT FROM (v.display_body #>> '{details,state}'::text[])))), (0)::bigint)))) ended ON (true))
   LEFT JOIN mash.project_lookup project ON project.group_id=r.group_id AND project.node_id=r.node_id
     AND project.scope_hash=sha256(convert_to(r.scope,'UTF8')) AND project.scope=convert_to(r.scope,'UTF8')
  WHERE ((r.group_id = s.group_id) AND (r.node_id = ANY (s.nodes)) AND (NOT r.forgotten));

CREATE OR REPLACE VIEW mash_analytics_v1.memory_misses WITH (security_barrier='true') AS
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
    origin.chat_id,
    project.project_key,
    project.project_name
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
   LEFT JOIN mash.project_lookup project ON project.group_id=u.group_id AND project.node_id=u.node_id
     AND project.kind=CASE u.parameters #>> '{scope,kind}' WHEN 'repository' THEN 'repository' WHEN 'local_project' THEN 'folder' END
     AND project.value_hash=sha256(convert_to(coalesce(u.parameters #>> '{scope,identity}',u.parameters #>> '{scope,path}'),'UTF8'))
     AND project.value=convert_to(coalesce(u.parameters #>> '{scope,identity}',u.parameters #>> '{scope,path}'),'UTF8')
  WHERE ((u.group_id = s.group_id) AND (u.node_id = ANY (s.nodes)) AND (u.operation = 'recall_records'::text) AND (u.outcome = 'ok'::text) AND (u.result_count = 0) AND (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones t
          WHERE ((t.group_id = u.group_id) AND (t.node_id = u.node_id) AND (t.chat_id = u.caller_session))))));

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
    m.content_fingerprint,
    m.context_parent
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
    content_fingerprint,
    context_parent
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
    m.content_fingerprint,
    m.context_parent
   FROM ((mash.messages m
     JOIN mash.machines machine USING (group_id, node_id))
     LEFT JOIN mash.message_payloads p USING (group_id, node_id, id))
  WHERE ((m.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))) AND (m.node_id = ANY (( SELECT authorized_scope.nodes
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))::text[])) AND (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones t
          WHERE ((t.group_id = m.group_id) AND (t.node_id = m.node_id) AND (t.chat_id = m.chat_id))))));

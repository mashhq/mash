-- Schema 32: projects. A project is one named thing known by identifiers:
-- repository addresses, the same on every machine of a group, and folders on
-- one machine. Chats and memory records each gain a `project_id` the service
-- derives from what the client uploaded. It upgrades the previous schema in
-- place and in one transaction.
--
-- No stored row is rewritten: the new columns are nullable without a
-- default, and a chat's folder and address and a record's scope stay what
-- was uploaded. Addresses are compared by a key only the service computes
-- (`mash_model::project`), so this migration assigns nothing. It leaves each
-- group's `derived_version` absent, and the service derives the projects of
-- stored chats and records when it starts, and again whenever the rules'
-- version rises.

-- Fence the previous release's writers first: after this commits, none of
-- them can add a chat or record without its project.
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

-- A project. `name_source` and `style_source` say whether Mash's rules or
-- the person set them: a detected name follows the newest repository
-- address. `colour` is a dashboard palette role and `icon` a name from the
-- fixed topic-icon list; both lists grow, so the service validates them. A
-- merged project keeps its row and names the project it went into, so its
-- ID still resolves and the merge can be undone.
CREATE TABLE mash.projects (
    group_id text NOT NULL,
    id text NOT NULL,
    name text NOT NULL,
    name_source text DEFAULT 'detected'::text NOT NULL,
    colour text,
    icon text,
    style_source text DEFAULT 'detected'::text NOT NULL,
    created_at bigint NOT NULL,
    updated_at bigint NOT NULL,
    merged_into text,
    CONSTRAINT projects_group_id_check CHECK ((group_id <> ''::text)),
    CONSTRAINT projects_id_check CHECK ((id <> ''::text)),
    CONSTRAINT projects_name_check CHECK (((name <> ''::text) AND (octet_length(name) <= 120))),
    CONSTRAINT projects_name_source_check CHECK ((name_source = ANY (ARRAY['detected'::text, 'confirmed'::text]))),
    CONSTRAINT projects_style_source_check CHECK ((style_source = ANY (ARRAY['detected'::text, 'confirmed'::text]))),
    CONSTRAINT projects_merged_into_check CHECK ((merged_into IS DISTINCT FROM id)),
    PRIMARY KEY (group_id, id),
    FOREIGN KEY (group_id, merged_into) REFERENCES mash.projects(group_id, id)
);

-- What a project is known by. The key makes an identifier belong to at most
-- one project. A repository names no machine (`node_id` is empty); a folder
-- is one machine's absolute path. `value` is the service's key for the
-- address or path and `display_value` the same after credential masking.
-- `reason` names the rule that attached it.
CREATE TABLE mash.project_identifiers (
    group_id text NOT NULL,
    kind text NOT NULL,
    node_id text NOT NULL,
    value text NOT NULL,
    display_value text NOT NULL,
    project_id text NOT NULL,
    source text NOT NULL,
    reason text NOT NULL,
    attached_at bigint NOT NULL,
    CONSTRAINT project_identifiers_kind_check CHECK ((kind = ANY (ARRAY['repository'::text, 'folder'::text]))),
    CONSTRAINT project_identifiers_node_check CHECK (((kind = 'folder'::text) = (node_id <> ''::text))),
    CONSTRAINT project_identifiers_value_check CHECK ((value <> ''::text)),
    CONSTRAINT project_identifiers_source_check CHECK ((source = ANY (ARRAY['detected'::text, 'confirmed'::text]))),
    PRIMARY KEY (group_id, kind, node_id, value),
    FOREIGN KEY (group_id, project_id) REFERENCES mash.projects(group_id, id) ON DELETE CASCADE
);

CREATE INDEX project_identifiers_project ON mash.project_identifiers USING btree (group_id, project_id);

-- "This identifier is not this project": the person detached it or answered
-- a suggestion with keep separate. No rule attaches it there again.
CREATE TABLE mash.project_exclusions (
    group_id text NOT NULL,
    kind text NOT NULL,
    node_id text NOT NULL,
    value text NOT NULL,
    project_id text NOT NULL,
    decided_at bigint NOT NULL,
    CONSTRAINT project_exclusions_kind_check CHECK ((kind = ANY (ARRAY['repository'::text, 'folder'::text]))),
    PRIMARY KEY (group_id, kind, node_id, value, project_id),
    FOREIGN KEY (group_id, project_id) REFERENCES mash.projects(group_id, id) ON DELETE CASCADE
);

-- Two identifiers seen together that no rule joined: what suggestions are
-- made of. Never a name alone.
CREATE TABLE mash.project_evidence (
    group_id text NOT NULL,
    kind text NOT NULL,
    node_id text NOT NULL,
    value text NOT NULL,
    other_kind text NOT NULL,
    other_node_id text NOT NULL,
    other_value text NOT NULL,
    reason text NOT NULL,
    seen_at bigint NOT NULL,
    CONSTRAINT project_evidence_kind_check CHECK (((kind = ANY (ARRAY['repository'::text, 'folder'::text])) AND (other_kind = ANY (ARRAY['repository'::text, 'folder'::text])))),
    PRIMARY KEY (group_id, kind, node_id, value, other_kind, other_node_id, other_value, reason)
);

-- The person's decisions in order, from any machine of the group. `detail`
-- holds what moved and where it was before, so the inverse is exact.
CREATE TABLE mash.project_decisions (
    group_id text NOT NULL,
    sequence bigint GENERATED ALWAYS AS IDENTITY,
    decided_at bigint NOT NULL,
    node_id text NOT NULL,
    action text NOT NULL,
    project_id text,
    detail jsonb NOT NULL,
    CONSTRAINT project_decisions_action_check CHECK ((action <> ''::text)),
    PRIMARY KEY (group_id, sequence)
);

CREATE INDEX project_decisions_project ON mash.project_decisions USING btree (group_id, project_id, sequence);

-- One row per group. `revision` rises with every change to a project, an
-- identifier or what belongs to a project. `derived_version` is the version
-- of the rules the stored chats and records were last assigned with.
CREATE TABLE mash.project_state (
    group_id text NOT NULL,
    revision bigint DEFAULT 0 NOT NULL,
    derived_version integer DEFAULT 0 NOT NULL,
    CONSTRAINT project_state_revision_check CHECK ((revision >= 0)),
    PRIMARY KEY (group_id)
);

-- Membership, derived by the service and never uploaded. `checkout_root` and
-- `checkout_main` are facts a client may upload: the top folder of the Git
-- checkout a chat ran in and, for a linked worktree, its main checkout.
ALTER TABLE mash.chats
    ADD COLUMN project_id text,
    ADD COLUMN checkout_root bytea,
    ADD COLUMN checkout_main bytea,
    ADD CONSTRAINT chats_project_fkey FOREIGN KEY (group_id, project_id) REFERENCES mash.projects(group_id, id);

ALTER TABLE mash.records
    ADD COLUMN project_id text,
    ADD CONSTRAINT records_project_fkey FOREIGN KEY (group_id, project_id) REFERENCES mash.projects(group_id, id);

-- The project a logged read named, as it was when the read was made.
ALTER TABLE mash.usage_events ADD COLUMN project_id text;

CREATE INDEX chats_project_id ON mash.chats USING btree (group_id, project_id) WHERE (project_id IS NOT NULL);
CREATE INDEX records_project_id ON mash.records USING btree (group_id, project_id) WHERE (project_id IS NOT NULL);

-- The released views keep their columns and gain the project last.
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
    c.project_id,
    ( SELECT p.name
           FROM mash.projects p
          WHERE ((p.group_id = c.group_id) AND (p.id = c.project_id))) AS project_name
   FROM (mash.chats c
     JOIN mash.machines m USING (group_id, node_id))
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
    r.project_id,
    ( SELECT p.name
           FROM mash.projects p
          WHERE ((p.group_id = r.group_id) AND (p.id = r.project_id))) AS project_name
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
  WHERE ((r.group_id = s.group_id) AND (r.node_id = ANY (s.nodes)) AND (NOT r.forgotten));

-- The authorized group's projects, merged ones included, and what each is
-- known by. A folder is shown only for an authorized machine.
CREATE VIEW mash_analytics_v1.projects WITH (security_barrier='true') AS
 SELECT p.group_id,
    p.id,
    p.name,
    p.colour,
    p.icon,
    to_timestamp(((p.created_at)::double precision / (1000)::double precision)) AS created_at,
    to_timestamp(((p.updated_at)::double precision / (1000)::double precision)) AS updated_at,
    p.merged_into
   FROM mash.projects p
  WHERE (p.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes)));

CREATE VIEW mash_analytics_v1.project_identifiers WITH (security_barrier='true') AS
 SELECT i.group_id,
    i.project_id,
    i.kind,
    NULLIF(i.node_id, ''::text) AS machine,
    i.display_value AS value,
    i.source,
    i.reason,
    to_timestamp(((i.attached_at)::double precision / (1000)::double precision)) AS attached_at
   FROM mash.project_identifiers i
  WHERE ((i.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))) AND ((i.node_id = ''::text) OR (i.node_id = ANY (( SELECT authorized_scope.nodes
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))::text[]))));

GRANT SELECT ON TABLE mash_analytics_v1.projects TO mash_analytics_reader;
GRANT SELECT ON TABLE mash_analytics_v1.project_identifiers TO mash_analytics_reader;

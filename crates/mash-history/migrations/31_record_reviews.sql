-- Schema 31: the person's decisions about memory records, written from any
-- machine in the group. A review is about one revision of one record and is
-- stored beside it, under the machine that owns the record; the owner's own
-- revisions are never rewritten. A review applies only while that revision is
-- the record's current one, so the owner's next revision ends it. It upgrades
-- the previous schema in place and in one transaction; no stored row changes.
--
-- `keep` makes a candidate read as established, `withdraw` makes a record
-- read as withdrawn from the review's time, `holds` settles a contradiction
-- for this record (the other record of the pair gets a `withdraw` naming
-- it), `both_hold` says a pair does not conflict (one row on each record),
-- and `still_holds` restarts the 90 days after which an unasked record needs
-- the person.

-- Fence the previous release's writers: this build advertises schema 31.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog'
    AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '31' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- `node_id` is the machine that owns the record and `reviewer_node` the one
-- whose credential wrote the review. The related record of a pair is on the
-- record's own machine, as record links are. An agent's review cites the
-- person's reply in a chat on the reviewer's machine; the dashboard's cites
-- nothing. Forgetting the record removes its reviews with its revisions.
CREATE TABLE mash.record_reviews (
    group_id text NOT NULL,
    node_id text NOT NULL,
    record_id text NOT NULL,
    revision bigint NOT NULL,
    action text NOT NULL,
    related_id text,
    related_revision bigint,
    reviewed_at bigint NOT NULL,
    reviewer_node text NOT NULL,
    via text NOT NULL,
    evidence_chat text,
    evidence_message text,
    operation_id text NOT NULL,
    CONSTRAINT record_reviews_action_check CHECK ((action = ANY (ARRAY['keep'::text, 'withdraw'::text, 'holds'::text, 'both_hold'::text, 'still_holds'::text]))),
    CONSTRAINT record_reviews_via_check CHECK ((via = ANY (ARRAY['dashboard'::text, 'agent'::text]))),
    CONSTRAINT record_reviews_related_check CHECK (((related_id IS NULL) = (related_revision IS NULL))),
    CONSTRAINT record_reviews_evidence_check CHECK ((((evidence_chat IS NULL) = (evidence_message IS NULL)) AND ((via <> 'agent'::text) OR (evidence_chat IS NOT NULL)))),
    FOREIGN KEY (group_id, node_id, record_id, revision) REFERENCES mash.record_revisions(group_id, node_id, record_id, revision) ON DELETE CASCADE
);

-- One decision of a kind per revision, and per pair for the pair's actions.
CREATE UNIQUE INDEX record_reviews_decision ON mash.record_reviews USING btree (group_id, node_id, record_id, revision, action, COALESCE(related_id, ''::text));
-- Forgetting a record removes the reviews that name it as the other record.
CREATE INDEX record_reviews_related ON mash.record_reviews USING btree (group_id, node_id, related_id) WHERE (related_id IS NOT NULL);
-- Forgetting a chat removes the reviews that cite it.
CREATE INDEX record_reviews_evidence ON mash.record_reviews USING btree (group_id, reviewer_node, evidence_chat) WHERE (evidence_chat IS NOT NULL);

-- A revision's masked body as its reviews make it read: established once
-- kept, withdrawn once withdrawn. The service's own reads call it for a
-- record's current revision; the analytical views below say the same inline,
-- because their reader may not run it.
CREATE FUNCTION mash.effective_body(v mash.record_revisions) RETURNS jsonb
    LANGUAGE sql STABLE
    SET search_path TO 'pg_catalog'
    AS $$
SELECT CASE
        WHEN EXISTS (SELECT 1 FROM mash.record_reviews d
                     WHERE d.group_id = (v).group_id AND d.node_id = (v).node_id
                       AND d.record_id = (v).record_id AND d.revision = (v).revision
                       AND d.action = 'withdraw')
            THEN jsonb_set(kept.body, '{details,state}', '"withdrawn"'::jsonb)
        ELSE kept.body
    END
FROM (SELECT CASE
        WHEN EXISTS (SELECT 1 FROM mash.record_reviews d
                     WHERE d.group_id = (v).group_id AND d.node_id = (v).node_id
                       AND d.record_id = (v).record_id AND d.revision = (v).revision
                       AND d.action = 'keep')
            THEN jsonb_set((v).display_body, '{review}', '"established"'::jsonb)
        ELSE (v).display_body
    END AS body) kept
$$;

REVOKE ALL ON FUNCTION mash.effective_body(mash.record_revisions) FROM PUBLIC;

-- The released view keeps its rows and columns and gains four last: the
-- latest review of the record's current revision and when it was made, and
-- the state and review the record reads with once its reviews are applied.
-- `state`, `review` and `conflicted` stay what the owner wrote.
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
        END AS effective_review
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

-- Every review of a live record, one row each. `applies` says the review is
-- of the record's current revision, so it still decides how the record
-- reads; a review of an earlier revision is history. `reviewer_machine` is
-- the machine whose credential wrote it, `via` the dashboard or an agent.
CREATE VIEW mash_analytics_v1.memory_reviews WITH (security_barrier='true') AS
 SELECT d.group_id,
    d.node_id,
    r.source_id,
    d.record_id,
    d.revision,
    d.action,
    to_timestamp(((d.reviewed_at)::double precision / (1000)::double precision)) AS reviewed_at,
    d.via,
    d.reviewer_node AS reviewer_machine,
    d.related_id,
    (d.revision = r.revision) AS applies,
    r.machine
   FROM (mash.record_reviews d
     JOIN mash_analytics_v1.memory_records r ON (((r.group_id = d.group_id) AND (r.node_id = d.node_id) AND (r.id = d.record_id))));

GRANT SELECT ON TABLE mash_analytics_v1.memory_reviews TO mash_analytics_reader;

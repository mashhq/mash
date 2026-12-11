-- Schema 28: memory records, their history and their links as analytical
-- views, and the time each link was made. It upgrades schema 27 in place and
-- in one transaction; SQLx refuses a ledger that records a schema this build
-- does not contain, before applying anything.
--
-- No stored row changes. Links made before this schema keep a null
-- `linked_at`; the views read a supersession's time from its successor's
-- first revision instead. Which agent saved a record is derived from the chat
-- its first revision cites, never from the caller's free-text `recorded_by`.

-- Fence the previous release's writers first: after this commits, none of
-- them can add a link without its time.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog'
    AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '28' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- Nullable without a default: no table rewrite.
ALTER TABLE mash.record_links ADD COLUMN linked_at bigint;

-- Every live record at its current revision, whatever its state or evidence.
-- `chat_id` is the chat that holds revision 1's first endorsement, else its
-- first evidence, and `agent` that chat's provider. Forgetting a chat removes
-- every record that cites it, so the chat is never a forgotten one.
-- `evidence_current` is the predicate `memories` filters on.
CREATE VIEW mash_analytics_v1.memory_records WITH (security_barrier='true') AS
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
    r.node_id AS machine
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

-- What happened to each live record, one row per change: its revisions
-- (saved, revised, accepted, superseded, withdrawn), its confirmations and the
-- support or contradiction links it made. Supersession appears as the old
-- record's `superseded` and the successor's `saved`, each naming the other.
-- The chat and agent come from the evidence of the revision that made the
-- change: the successor's first revision for `superseded`, the confirming
-- message's chat for `confirmed`, none for `linked`.
CREATE VIEW mash_analytics_v1.memory_events WITH (security_barrier='true') AS
 SELECT r.group_id,
    r.node_id,
    r.source_id,
    r.id AS record_id,
    to_timestamp(((change.at_ms)::double precision / (1000)::double precision)) AS occurred_at,
    change.event,
    change.revision,
    origin.chat_id,
    origin.agent,
    r.machine,
    change.related_id
   FROM ((mash_analytics_v1.memory_records r
     CROSS JOIN LATERAL ( SELECT step.recorded_at AS at_ms,
            step.event,
            step.revision,
                CASE
                    WHEN (step.event = 'superseded'::text) THEN successor.source_id
                    WHEN (step.revision = 1) THEN predecessor.target_id
                    ELSE NULL::text
                END AS related_id,
                CASE
                    WHEN ((step.event = 'superseded'::text) AND (successor.source_id IS NOT NULL)) THEN successor.source_id
                    ELSE r.id
                END AS origin_record,
                CASE
                    WHEN ((step.event = 'superseded'::text) AND (successor.source_id IS NOT NULL)) THEN (1)::bigint
                    ELSE step.revision
                END AS origin_revision,
            NULL::text AS origin_message
           FROM ((( SELECT changed.revision,
                    changed.recorded_at,
                        CASE
                            WHEN (changed.revision = 1) THEN 'saved'::text
                            WHEN ((changed.state = 'superseded'::text) AND (changed.previous_state IS DISTINCT FROM 'superseded'::text)) THEN 'superseded'::text
                            WHEN ((changed.state = 'withdrawn'::text) AND (changed.previous_state IS DISTINCT FROM 'withdrawn'::text)) THEN 'withdrawn'::text
                            WHEN (((changed.state = 'accepted'::text) AND (changed.previous_state = 'proposed'::text)) OR ((changed.review = 'established'::text) AND (changed.previous_review = 'candidate'::text))) THEN 'accepted'::text
                            ELSE 'revised'::text
                        END AS event
                   FROM ( SELECT w.revision,
                            w.recorded_at,
                            (w.display_body #>> '{details,state}'::text[]) AS state,
                            (w.display_body ->> 'review'::text) AS review,
                            lag((w.display_body #>> '{details,state}'::text[])) OVER (ORDER BY w.revision) AS previous_state,
                            lag((w.display_body ->> 'review'::text)) OVER (ORDER BY w.revision) AS previous_review
                           FROM mash.record_revisions w
                          WHERE ((w.group_id = r.group_id) AND (w.node_id = r.node_id) AND (w.record_id = r.id))) changed) step
             LEFT JOIN mash.record_links successor ON (((successor.group_id = r.group_id) AND (successor.node_id = r.node_id) AND (successor.target_id = r.id) AND (successor.relation = 'supersedes'::text))))
             LEFT JOIN mash.record_links predecessor ON (((predecessor.group_id = r.group_id) AND (predecessor.node_id = r.node_id) AND (predecessor.source_id = r.id) AND (predecessor.relation = 'supersedes'::text))))
        UNION ALL
         SELECT c.confirmed_at,
            'confirmed'::text,
            c.revision,
            NULL::text,
            r.id,
            c.revision,
            c.message_id
           FROM mash.record_confirmations c
          WHERE ((c.group_id = r.group_id) AND (c.node_id = r.node_id) AND (c.record_id = r.id))
        UNION ALL
         SELECT l.linked_at,
            'linked'::text,
            NULL::bigint,
            l.target_id,
            NULL::text,
            NULL::bigint,
            NULL::text
           FROM mash.record_links l
          WHERE ((l.group_id = r.group_id) AND (l.node_id = r.node_id) AND (l.source_id = r.id) AND (l.relation <> 'supersedes'::text))) change)
     LEFT JOIN LATERAL ( SELECT e.chat_id,
            c.provider AS agent
           FROM (mash.record_evidence e
             LEFT JOIN mash.chats c ON (((c.group_id = e.group_id) AND (c.node_id = e.node_id) AND (c.id = e.chat_id))))
          WHERE ((e.group_id = r.group_id) AND (e.node_id = r.node_id) AND (e.record_id = change.origin_record) AND (e.revision = change.origin_revision) AND ((change.origin_message IS NULL) OR (e.message_id = change.origin_message)))
          ORDER BY (e.purpose IS DISTINCT FROM 'endorsement'::text), e."position"
         LIMIT 1) origin ON (true));

-- Links between live records. A supersession made before schema 28 reads the
-- time its successor was first saved; other links made before then read null.
CREATE VIEW mash_analytics_v1.memory_links WITH (security_barrier='true') AS
 SELECT l.group_id,
    l.node_id,
    r.source_id,
    l.source_id AS record_id,
    l.target_id,
    l.relation,
    to_timestamp(((COALESCE(l.linked_at,
        CASE
            WHEN (l.relation = 'supersedes'::text) THEN first.recorded_at
            ELSE NULL::bigint
        END))::double precision / (1000)::double precision)) AS linked_at,
    r.machine
   FROM ((mash.record_links l
     JOIN mash_analytics_v1.memory_records r ON (((r.group_id = l.group_id) AND (r.node_id = l.node_id) AND (r.id = l.source_id))))
     JOIN mash.record_revisions first ON (((first.group_id = l.group_id) AND (first.node_id = l.node_id) AND (first.record_id = l.source_id) AND (first.revision = 1))));

-- The released view keeps its rows and columns and gains these last.
CREATE OR REPLACE VIEW mash_analytics_v1.memories WITH (security_barrier='true') AS
 SELECT r.group_id,
    r.node_id,
    r.source_id,
    r.id,
    r.kind,
    r.scope,
    r.revision,
    r.body,
    r.recorded_at,
    r.analytical_nul,
    r.agent,
    r.machine,
    r.state,
    r.review
   FROM mash_analytics_v1.memory_records r
  WHERE r.evidence_current;

GRANT SELECT ON TABLE mash_analytics_v1.memory_records TO mash_analytics_reader;
GRANT SELECT ON TABLE mash_analytics_v1.memory_events TO mash_analytics_reader;
GRANT SELECT ON TABLE mash_analytics_v1.memory_links TO mash_analytics_reader;

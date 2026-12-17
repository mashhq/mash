-- Schema 56: the analytical memory views check a record's evidence by key.
-- memory_records (and memories, which reads it) tested every citation with
-- a NOT EXISTS over the evidence joined to its messages; PostgreSQL turned
-- that into an anti join whose inner side joined all evidence to all
-- messages and payloads, so reading one memory scanned the whole history,
-- and a nested plan of it took seconds (mash-db0y). The same test now runs
-- per record and per citation through the primary keys. Its rows, columns,
-- masking and scope are unchanged.
--
-- No stored row changes and no search view is invalidated.

-- Fence the previous release's writers first, as every schema does.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '56' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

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
    -- Each citation is checked against its own message and payload, each
    -- found by its key. Scalar subqueries are never pulled up into a join,
    -- so this reads one record's evidence, never every message and payload,
    -- whichever join methods the planner may use.
    (NOT COALESCE(( SELECT bool_or((COALESCE(( SELECT ((m.content_fingerprint <> e.fingerprint) OR ((e.source_role IS NOT NULL) AND (m.role <> e.source_role)) OR COALESCE(( SELECT ((p.content IS NULL) OR (POSITION((e.quote) IN (p.content)) = 0)) IS TRUE
                           FROM mash.message_payloads p
                          WHERE ((p.group_id = m.group_id) AND (p.node_id = m.node_id) AND (p.id = m.id))), true)) IS TRUE
                   FROM mash.messages m
                  WHERE ((m.group_id = e.group_id) AND (m.node_id = e.node_id) AND (m.chat_id = e.chat_id) AND (m.id = e.message_id))), true) OR (EXISTS ( SELECT 1
                   FROM mash.tombstones t
                  WHERE ((t.group_id = e.group_id) AND (t.node_id = e.node_id) AND (t.chat_id = e.chat_id))))))
           FROM mash.record_evidence e
          WHERE ((e.group_id = r.group_id) AND (e.node_id = r.node_id) AND (e.record_id = r.id) AND (e.revision = r.revision))), false)) AS evidence_current,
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


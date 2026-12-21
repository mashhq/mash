WITH saved AS MATERIALIZED (
    SELECT r.source_id, r.id AS record_id, r.revision, r.recorded_at,
           r.effective_at, r.ended_at, left(r.body, 851) AS statement,
           left(r.rationale, 851) AS rationale, r.decided_by,
           r.effective_state AS state, r.effective_review AS review, r.conflicted
      FROM memory_records r
     WHERE r.kind = 'decision' AND r.evidence_current AND r.body IS NOT NULL
       /* saved subject */
       /* recorded cutoff */
     ORDER BY r.recorded_at DESC, r.source_id, r.id
     LIMIT 13
), keyed_evidence AS MATERIALIZED (
    SELECT e.source_id, e.record_id, e.revision, e.chat_id, e.message_id, left(e.quote, 851) AS quote
      FROM evidence e
     WHERE (e.source_id, e.record_id, e.revision) IN (
         SELECT source_id, record_id, revision FROM saved
     )
), anchored AS MATERIALIZED (
    SELECT DISTINCT ON (s.source_id, s.record_id) s.*, e.chat_id, e.message_id, e.quote, m.node,
           m.created_at AS cited_at
      FROM keyed_evidence e JOIN saved s USING (source_id, record_id, revision)
      CROSS JOIN LATERAL (
          SELECT node, created_at FROM messages
           WHERE (source_id, chat_id, id) = (e.source_id, e.chat_id, e.message_id)
           LIMIT 1
      ) m
     ORDER BY s.source_id, s.record_id, m.created_at DESC NULLS LAST, e.message_id
), observed AS MATERIALIZED (
    SELECT f.source_id, f.chat_id, f.message_id, f.node, f.recorded_at, f.subject,
           left(f.statement, 851) AS statement, left(f.quote, 851) AS quote, m.created_at AS cited_at
      FROM (
          SELECT source_id, chat_id, message_id, node, written_at AS recorded_at, subject, statement, quote
            FROM annotation_facts
           WHERE facet = 'choice' AND latest AND state = 'current' AND message_id IS NOT NULL
             /* observed subject */
      ) f
      CROSS JOIN LATERAL (
          SELECT created_at FROM messages
           WHERE (source_id, chat_id, id) = (f.source_id, f.chat_id, f.message_id)
           LIMIT 1
      ) m
     WHERE NOT EXISTS (
           SELECT 1 FROM anchored a
            WHERE (a.source_id, a.chat_id, a.message_id) = (f.source_id, f.chat_id, f.message_id)
              AND lower(a.statement) = lower(f.statement)
       )
       /* recorded cutoff */
     ORDER BY m.created_at DESC, f.source_id, f.chat_id, f.message_id, f.statement
     LIMIT 13
), decisions AS (
    SELECT source_id, record_id, chat_id, message_id, node, statement, rationale, quote,
           NULL::text AS subject, state, review, decided_by, conflicted, effective_at, ended_at,
           recorded_at, cited_at
      FROM anchored
    UNION ALL
    SELECT source_id, NULL, chat_id, message_id, node, statement, NULL, quote,
           subject, NULL, NULL, NULL, NULL, NULL, NULL, recorded_at, cited_at
      FROM observed
)
SELECT * FROM decisions
 ORDER BY cited_at DESC, source_id, chat_id, message_id, record_id NULLS LAST, statement

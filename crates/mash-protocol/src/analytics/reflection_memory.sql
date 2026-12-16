WITH replaced AS (
    SELECT source_id, record_id, target_id FROM memory_links
    WHERE relation = 'supersedes'
      AND linked_at >= CAST($from AS TIMESTAMPTZ) AND linked_at < CAST($to AS TIMESTAMPTZ)
), reviewed_away AS (
    -- The person's review withdrawing a record's current revision, and when.
    SELECT source_id, record_id, max(reviewed_at) AS at FROM memory_reviews
    WHERE applies AND action = 'withdraw'
    GROUP BY source_id, record_id
), read_records AS (
    -- Each record as it reads once the person's reviews are applied: kept
    -- reads established, and withdrawn by review reads withdrawn from the
    -- review's time.
    SELECT r.source_id, r.machine, r.id, r.revision, r.kind, r.body,
           r.effective_state AS state, r.effective_review AS review,
           r.project, r.project_key, r.project_name, r.agent, r.chat_id, r.first_saved_at,
           CASE WHEN r.effective_state = 'withdrawn' AND r.state IS DISTINCT FROM 'withdrawn'
                THEN w.at ELSE r.ended_at END AS ended_at
    FROM memory_records r LEFT JOIN reviewed_away w
      ON w.source_id = r.source_id AND w.record_id = r.id
), held AS (
    SELECT r.* FROM read_records r
    WHERE (r.first_saved_at >= CAST($from AS TIMESTAMPTZ)
           AND r.first_saved_at < CAST($to AS TIMESTAMPTZ))
       OR (r.state = 'withdrawn' AND r.ended_at >= CAST($from AS TIMESTAMPTZ)
           AND r.ended_at < CAST($to AS TIMESTAMPTZ))
       OR EXISTS (SELECT 1 FROM replaced l WHERE l.source_id = r.source_id
                  AND (l.record_id = r.id OR l.target_id = r.id))
), cited AS (
    -- One message a record cites, from the chat it was saved in when it has
    -- one there. Only records whose evidence still holds have any.
    SELECT DISTINCT ON (e.source_id, e.record_id)
           e.source_id, e.record_id, e.chat_id, e.message_id, e.quote
    FROM evidence e JOIN held h
      ON e.source_id = h.source_id AND e.record_id = h.id AND e.revision = h.revision
    ORDER BY e.source_id, e.record_id, (e.chat_id IS DISTINCT FROM h.chat_id), e.chat_id,
             e.message_id
)
SELECT h.source_id, h.machine AS node, h.id, h.revision, h.kind, h.body, h.state, h.review,
       h.project, h.agent,
       CAST(floor(extract(epoch FROM h.first_saved_at) * 1000) AS BIGINT) AS first_saved_at,
       CAST(floor(extract(epoch FROM h.ended_at) * 1000) AS BIGINT) AS ended_at,
       c.chat_id AS evidence_chat_id, c.message_id AS evidence_message_id,
       c.quote AS evidence_quote, h.project_key, h.project_name
FROM held h LEFT JOIN cited c ON c.source_id = h.source_id AND c.record_id = h.id
ORDER BY h.source_id, h.id

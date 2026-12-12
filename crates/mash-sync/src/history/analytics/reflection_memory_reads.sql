WITH asked AS (
    -- An asked read is one an agent or a command made: not the plugin hook's
    -- showing, and not the dashboard's own lists and pages.
    SELECT r.source_id, r.record_id, count(*) AS asked,
           -- One agent a line: the separator is a line break.
           string_agg(DISTINCT r.agent, '
' ORDER BY r.agent) AS agents
    FROM memory_reads r
    WHERE r.asked AND r.tool <> 'dashboard'
      AND r.read_at >= CAST($from AS TIMESTAMPTZ) AND r.read_at < CAST($to AS TIMESTAMPTZ)
    GROUP BY r.source_id, r.record_id
    ORDER BY asked DESC, r.source_id, r.record_id
    LIMIT 10
), cited AS (
    SELECT DISTINCT ON (e.source_id, e.record_id)
           e.source_id, e.record_id, e.chat_id, e.message_id, e.quote
    FROM evidence e JOIN memory_records h
      ON e.source_id = h.source_id AND e.record_id = h.id AND e.revision = h.revision
    JOIN asked a ON a.source_id = h.source_id AND a.record_id = h.id
    ORDER BY e.source_id, e.record_id, (e.chat_id IS DISTINCT FROM h.chat_id), e.chat_id,
             e.message_id
)
SELECT h.source_id, h.machine AS node, h.id, h.revision, h.kind, h.body, h.state, h.review,
       h.project, h.agent,
       CAST(floor(extract(epoch FROM h.first_saved_at) * 1000) AS BIGINT) AS first_saved_at,
       CAST(floor(extract(epoch FROM h.ended_at) * 1000) AS BIGINT) AS ended_at,
       c.chat_id AS evidence_chat_id, c.message_id AS evidence_message_id,
       c.quote AS evidence_quote, h.project_key, h.project_name, a.asked, a.agents
FROM asked a
JOIN memory_records h ON h.source_id = a.source_id AND h.id = a.record_id
LEFT JOIN cited c ON c.source_id = h.source_id AND c.record_id = h.id
ORDER BY a.asked DESC, h.source_id, h.id

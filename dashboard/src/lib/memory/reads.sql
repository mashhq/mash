-- How often each record was asked for and shown, by the agent that read it.
-- Asked is a read an agent or a command made: not the plugin's showing
-- (asked is false) and not the dashboard's own lists and pages.
SELECT r.source_id, r.record_id, r.agent,
       count(*) FILTER (WHERE r.asked AND r.tool <> 'dashboard') AS asked,
       count(*) FILTER (WHERE NOT r.asked) AS shown,
       CAST(floor(extract(epoch FROM max(r.read_at)
            FILTER (WHERE r.asked AND r.tool <> 'dashboard')) * 1000) AS BIGINT) AS last_asked_at
FROM memory_reads r
GROUP BY r.source_id, r.record_id, r.agent
ORDER BY r.source_id, r.record_id, r.agent

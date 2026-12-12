-- Recalls that found nothing, newest first. The view holds no query text.
SELECT CAST(floor(extract(epoch FROM m.read_at) * 1000) AS BIGINT) AS read_at,
       m.tool, m.asked, m.scope_kind, m.project, m.agent, m.chat_id, m.node AS node_id,
       m.project_key, m.project_name
FROM memory_misses m
ORDER BY m.read_at DESC

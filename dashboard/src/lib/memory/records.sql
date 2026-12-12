-- Every saved record at its current revision, oldest first.
SELECT m.source_id, m.machine AS node_id, m.id AS record_id, m.kind,
       left(m.body, 280) AS statement, m.scope_kind, m.project, m.state, m.review,
       CAST(floor(extract(epoch FROM m.first_saved_at) * 1000) AS BIGINT) AS saved_at,
       CAST(floor(extract(epoch FROM m.recorded_at) * 1000) AS BIGINT) AS recorded_at,
       m.project_key, m.project_name
FROM memory_records m
ORDER BY m.first_saved_at, m.source_id, m.id

-- When the person last confirmed each record.
SELECT e.source_id, e.record_id,
       CAST(floor(extract(epoch FROM max(e.occurred_at)) * 1000) AS BIGINT) AS confirmed_at
FROM memory_events e
WHERE e.event = 'confirmed'
GROUP BY e.source_id, e.record_id
ORDER BY e.source_id, e.record_id

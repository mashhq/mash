SELECT source_id, record_id, target_id,
       CAST(floor(extract(epoch FROM linked_at) * 1000) AS BIGINT) AS linked_at
FROM memory_links
WHERE relation = 'supersedes'
  AND linked_at >= CAST($from AS TIMESTAMPTZ) AND linked_at < CAST($to AS TIMESTAMPTZ)
ORDER BY source_id, record_id, target_id

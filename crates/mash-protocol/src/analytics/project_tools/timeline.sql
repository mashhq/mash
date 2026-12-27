WITH recent AS MATERIALIZED (
    SELECT source_id,id,node,title,agent,started_at,updated_at
    FROM chats
    WHERE NOT is_subagent
      AND updated_at >= to_timestamp(CAST($after AS bigint)/1000.0)
      AND updated_at < to_timestamp(CAST($before AS bigint)/1000.0)
      AND (CASE WHEN CAST($key AS text) IS NULL THEN lower(project_name)=lower($name)
                 ELSE project_key=$key OR project=$key END)
    ORDER BY updated_at DESC,source_id,id
    LIMIT 33
)
SELECT c.id AS chat_id,c.node,left(c.title,200) AS title,c.agent,
       c.started_at,c.updated_at AS ended_at
FROM recent c
ORDER BY ended_at DESC,c.source_id,c.id

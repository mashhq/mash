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
       c.started_at,c.updated_at AS ended_at,
       topic.subject AS topic,topic.message_id AS topic_message_id,
       outcome.statement AS outcome,outcome.message_id AS outcome_message_id
FROM recent c
LEFT JOIN LATERAL (
    SELECT left(f.subject,140) AS subject,f.message_id
    FROM annotation_facts f
    WHERE (f.source_id,f.chat_id)=(c.source_id,c.id) AND f.latest AND f.state='current'
      AND f.facet='topic' AND nullif(f.subject,'') IS NOT NULL
    ORDER BY (f.source='person') DESC,f.written_at DESC,f.ordinal LIMIT 1
) topic ON true
LEFT JOIN LATERAL (
    SELECT left(f.statement,350) AS statement,f.message_id
    FROM annotation_facts f
    WHERE (f.source_id,f.chat_id)=(c.source_id,c.id) AND f.latest AND f.state='current'
      AND f.facet='outcome'
    ORDER BY (f.source='person') DESC,f.written_at DESC,f.ordinal LIMIT 1
) outcome ON true
ORDER BY ended_at DESC,c.source_id,c.id

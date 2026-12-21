WITH selected AS MATERIALIZED (
    SELECT source_id,id,node,title FROM chats WHERE ($project='' OR lower(project_name)=lower($project))
), outcomes AS MATERIALIZED (
    SELECT t.source_id,t.chat_id,t.id,c.node,c.title,coalesce(t.result_message_id,t.call_message_id) AS message_id,
           coalesce(t.completed_at,t.started_at) AS at,t.tool_name,t.program,t.status,t.exit_status
      FROM tool_calls t JOIN selected c ON (c.source_id,c.id)=(t.source_id,t.chat_id)
     WHERE t.pairing_status<>'ambiguous'
       AND ($tool='' OR lower(t.tool_name)=$tool OR lower(t.program)=$tool)
), failed AS MATERIALIZED (
    SELECT * FROM outcomes WHERE exit_status<>0 OR status IN ('failed','error','timeout','timed_out')
), successful AS (
    SELECT DISTINCT ON (source_id,chat_id,tool_name,program) source_id,chat_id,tool_name,program,message_id,at
      FROM outcomes
     WHERE (exit_status=0 OR (exit_status IS NULL AND status IN ('success','succeeded','ok','completed')))
       AND (status IS NULL OR status NOT IN ('failed','error','timeout','timed_out'))
     ORDER BY source_id,chat_id,tool_name,program,at DESC NULLS LAST,id
), grouped AS MATERIALIZED (
    SELECT f.tool_name,f.program,f.status,f.exit_status,count(*) AS failures,max(f.at) AS last_failed_at,
           count(DISTINCT (f.source_id,f.chat_id)) AS chats,
           count(DISTINCT (f.source_id,f.chat_id)) FILTER (WHERE s.at>f.at) AS chats_with_later_success
      FROM failed f LEFT JOIN successful s ON (s.source_id,s.chat_id)=(f.source_id,f.chat_id)
           AND (s.tool_name,s.program) IS NOT DISTINCT FROM (f.tool_name,f.program)
     GROUP BY f.tool_name,f.program,f.status,f.exit_status
), ranked AS (
    SELECT *,count(*) OVER () AS matching_groups,sum(failures) OVER () AS total_failures
      FROM grouped
     ORDER BY failures DESC,tool_name,program,status,exit_status LIMIT 13
)
SELECT g.tool_name AS tool,g.program,g.status,g.exit_status,g.failures,g.chats,g.chats_with_later_success,
       g.matching_groups,g.total_failures,g.last_failed_at,
       sample.node,sample.chat_id,sample.message_id,sample.at,left(sample.title,200) AS title,
       success.message_id AS later_success_id,success.at AS later_success_at
  FROM ranked g
 CROSS JOIN LATERAL (
     SELECT f.* FROM failed f LEFT JOIN successful s ON (s.source_id,s.chat_id)=(f.source_id,f.chat_id)
         AND (s.tool_name,s.program) IS NOT DISTINCT FROM (f.tool_name,f.program)
      WHERE (f.tool_name,f.program,f.status,f.exit_status) IS NOT DISTINCT FROM
            (g.tool_name,g.program,g.status,g.exit_status)
      ORDER BY (s.at>f.at) DESC NULLS LAST,f.at ASC NULLS LAST,f.source_id,f.chat_id,f.id LIMIT 1
 ) sample
 LEFT JOIN successful success ON (success.source_id,success.chat_id)=(sample.source_id,sample.chat_id)
      AND (success.tool_name,success.program) IS NOT DISTINCT FROM (g.tool_name,g.program) AND success.at>sample.at
 ORDER BY g.failures DESC,g.tool_name,g.program,g.status,g.exit_status

WITH periods AS (
    SELECT 'baseline' AS period,to_timestamp($baseline_start / 1000.0) AS starts,
           to_timestamp($baseline_end / 1000.0) AS ends
    UNION ALL SELECT 'current',to_timestamp($current_start / 1000.0),to_timestamp($current_end / 1000.0)
), selected AS MATERIALIZED (
    SELECT source_id,id,node,title,coalesce(project_key,project,'') AS project_key,project_name
      FROM chats WHERE ($project='' OR lower(project_name)=lower($project))
), chat_activity AS MATERIALIZED (
    SELECT p.period,m.source_id,m.chat_id,c.project_key,max(c.project_name) AS project_name,count(*) AS messages,
           count(*) FILTER (WHERE m.role='user' AND m.has_dialogue) AS user_messages,max(m.created_at) AS last_seen
      FROM messages m JOIN selected c ON (c.source_id,c.id)=(m.source_id,m.chat_id)
      JOIN periods p ON m.created_at>=p.starts AND m.created_at<p.ends
     GROUP BY p.period,m.source_id,m.chat_id,c.project_key
), activity AS (
    SELECT period,project_key,max(project_name) AS project_name,count(*) AS chats,count(DISTINCT source_id) AS active_sources,
           sum(messages)::bigint AS messages,sum(user_messages)::bigint AS user_messages
      FROM chat_activity GROUP BY GROUPING SETS ((period),(period,project_key))
), measured AS (
    SELECT p.period,c.project_key,count(*) AS measured_sessions,count(DISTINCT (s.source_id,s.chat_id)) AS chats_with_sessions,
           sum(s.active_ms)::bigint AS active_ms,sum(s.busy_ms)::bigint AS busy_ms
      FROM sessions s JOIN selected c ON (c.source_id,c.id)=(s.source_id,s.chat_id)
      JOIN periods p ON s.started_at>=p.starts AND s.started_at<p.ends
     GROUP BY GROUPING SETS ((p.period),(p.period,c.project_key))
), outcomes AS (
    SELECT p.period,c.project_key,count(*) FILTER (WHERE t.pairing_status<>'ambiguous'
             AND (t.exit_status<>0 OR t.status IN ('failed','error','timeout','timed_out'))) AS recorded_failures,
           count(*) FILTER (WHERE t.pairing_status<>'ambiguous'
             AND (t.exit_status IS NOT NULL OR t.status IN
                  ('failed','error','timeout','timed_out','success','succeeded','ok','completed','cancelled','canceled'))) AS calls_with_recorded_outcomes,
           count(*) AS tool_calls_with_time
      FROM tool_calls t JOIN selected c ON (c.source_id,c.id)=(t.source_id,t.chat_id)
      JOIN periods p ON coalesce(t.completed_at,t.started_at)>=p.starts AND coalesce(t.completed_at,t.started_at)<p.ends
     GROUP BY GROUPING SETS ((p.period),(p.period,c.project_key))
), top_projects AS (
    SELECT a.project_key,max(a.project_name) AS project_name,
           abs(coalesce(sum(s.active_ms) FILTER (WHERE a.period='current'),0)
               - coalesce(sum(s.active_ms) FILTER (WHERE a.period='baseline'),0)) AS change,
           sum(a.messages) AS messages
      FROM activity a LEFT JOIN measured s USING (period,project_key)
     WHERE $include_projects AND a.project_key IS NOT NULL AND a.project_key<>''
     GROUP BY a.project_key ORDER BY change DESC,messages DESC,a.project_key LIMIT 4
), scopes AS (
    SELECT NULL::text AS project_key,NULL::text AS project_name,NULL::numeric AS change,NULL::numeric AS messages
    UNION ALL SELECT * FROM top_projects
)
SELECT CASE WHEN q.project_key IS NULL THEN 'overall' ELSE 'project' END AS scope,q.project_key,q.project_name,
       p.period,p.starts,p.ends,coalesce(a.chats,0) AS chats,coalesce(a.active_sources,0) AS active_sources,
       coalesce(a.messages,0) AS messages,coalesce(a.user_messages,0) AS user_messages,
       coalesce(s.measured_sessions,0) AS measured_sessions,coalesce(s.chats_with_sessions,0) AS chats_with_sessions,
       coalesce(s.active_ms,0) AS active_ms,coalesce(s.busy_ms,0) AS busy_ms,
       coalesce(t.recorded_failures,0) AS recorded_failures,coalesce(t.calls_with_recorded_outcomes,0) AS calls_with_recorded_outcomes,
       coalesce(t.tool_calls_with_time,0) AS tool_calls_with_time,
       c.id AS chat_id,c.node,left(c.title,200) AS title
  FROM periods p CROSS JOIN scopes q
  LEFT JOIN activity a ON a.period=p.period AND a.project_key IS NOT DISTINCT FROM q.project_key
  LEFT JOIN measured s ON s.period=p.period AND s.project_key IS NOT DISTINCT FROM q.project_key
  LEFT JOIN outcomes t ON t.period=p.period AND t.project_key IS NOT DISTINCT FROM q.project_key
  LEFT JOIN LATERAL (
      SELECT a.source_id,a.chat_id FROM chat_activity a
       WHERE a.period=p.period AND (q.project_key IS NULL OR a.project_key=q.project_key)
       ORDER BY a.messages DESC,a.last_seen DESC,a.source_id,a.chat_id LIMIT 1
  ) sample ON true
  LEFT JOIN selected c ON (c.source_id,c.id)=(sample.source_id,sample.chat_id)
 ORDER BY (q.project_key IS NOT NULL),q.change DESC NULLS LAST,q.messages DESC NULLS LAST,q.project_key,p.starts,p.period

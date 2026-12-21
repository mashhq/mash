WITH selected AS MATERIALIZED (
    SELECT source_id,id,node,title,agent,updated_at,project_key,project_name
      FROM chats WHERE ($project = '' OR lower(project_name) = lower($project))
), recent AS MATERIALIZED (
    SELECT * FROM selected ORDER BY updated_at DESC NULLS LAST,source_id,id LIMIT 8
), highlights AS (
    SELECT 'recent_chat' AS kind,c.source_id,c.id AS chat_id,c.node,m.id AS message_id,
           coalesce(m.created_at,c.updated_at) AS at,left(c.title,200) AS title,c.agent,
           coalesce(left(topic.subject,140),c.project_name) AS topic,left(m.dialogue_text,350) AS text,
           NULL::text AS status,1 AS priority
      FROM recent c
      LEFT JOIN LATERAL (
          SELECT id,created_at,dialogue_text FROM messages
           WHERE source_id=c.source_id AND chat_id=c.id AND has_dialogue AND role='user'
           ORDER BY ordinal DESC,id LIMIT 1
      ) m ON true
      LEFT JOIN LATERAL (
          SELECT coalesce(nullif(f.subject,''),f.statement) AS subject FROM annotation_facts f
           WHERE (f.source_id,f.chat_id)=(c.source_id,c.id) AND f.latest AND f.state='current'
             AND f.facet='topic'
           ORDER BY f.ordinal LIMIT 1
      ) topic ON true
    UNION ALL
    (SELECT CASE WHEN f.facet='choice' THEN 'recorded_choice' ELSE f.facet END,
            f.source_id,f.chat_id,c.node,f.message_id,m.created_at,left(c.title,200),c.agent,
            left(f.subject,140),left(f.statement,350),NULL,3
       FROM annotation_facts f JOIN selected c ON (c.source_id,c.id)=(f.source_id,f.chat_id)
       JOIN messages m ON (m.source_id,m.chat_id,m.id)=(f.source_id,f.chat_id,f.message_id)
      WHERE f.latest AND f.state='current' AND f.facet IN ('choice','goal','outcome','friction')
      ORDER BY m.created_at DESC NULLS LAST,f.source_id,f.chat_id,f.ordinal LIMIT 6)
    UNION ALL
    (SELECT 'handoff',m.source_id,m.chat_id,c.node,m.id,m.created_at,left(c.title,200),c.agent,
            c.project_name,left(m.dialogue_text,350),NULL,2
       FROM messages m JOIN selected c ON (c.source_id,c.id)=(m.source_id,m.chat_id)
      WHERE m.has_dialogue AND m.role='assistant' AND left(m.dialogue_text,13)='Mash handoff:'
      ORDER BY m.created_at DESC NULLS LAST,m.source_id,m.chat_id,m.id LIMIT 4)
    UNION ALL
    (SELECT 'saved_decision',r.source_id,r.chat_id,c.node,ev.message_id,r.recorded_at,left(c.title,200),c.agent,
            c.project_name,left(r.body,250) || coalesce(' — ' || left(r.rationale,100),''),r.effective_state,2
       FROM memory_records r JOIN selected c ON (c.source_id,c.id)=(r.source_id,r.chat_id)
       JOIN LATERAL (
           SELECT e.message_id FROM evidence e
            WHERE (e.source_id,e.record_id,e.revision,e.chat_id)=(r.source_id,r.id,r.revision,r.chat_id)
            ORDER BY e.message_id LIMIT 1
       ) ev ON true
      WHERE r.kind='decision' AND r.evidence_current AND r.body IS NOT NULL
      ORDER BY r.recorded_at DESC,r.source_id,r.id LIMIT 4)
    UNION ALL
    (SELECT 'tool_failure',t.source_id,t.chat_id,c.node,coalesce(t.result_message_id,t.call_message_id),
            coalesce(t.completed_at,t.started_at),left(c.title,200),c.agent,
            c.project_name,left(coalesce(t.program,t.tool_name),140),
            coalesce(t.status,'nonzero exit') || coalesce(' (exit ' || t.exit_status::text || ')',''),2
       FROM tool_calls t JOIN selected c ON (c.source_id,c.id)=(t.source_id,t.chat_id)
      WHERE t.pairing_status<>'ambiguous'
        AND (t.exit_status<>0 OR t.status IN ('failed','error','timeout','timed_out'))
      ORDER BY coalesce(t.completed_at,t.started_at) DESC NULLS LAST,t.source_id,t.chat_id,t.id LIMIT 4)
), counts AS (
    SELECT count(*) AS chats, count(*) FILTER (WHERE EXISTS (
        SELECT 1 FROM annotations a WHERE (a.source_id,a.chat_id)=(c.source_id,c.id)
          AND a.latest AND a.state='current'
    )) AS annotated_chats FROM selected c
)
SELECT kind,chat_id,node,message_id,at,title,agent,topic,text,status,chats,annotated_chats FROM (
    SELECT 'coverage' AS kind,NULL::text AS chat_id,NULL::text AS node,NULL::text AS message_id,
           NULL::timestamptz AS at,NULL::text AS title,NULL::text AS agent,NULL::text AS topic,
           NULL::text AS text,NULL::text AS status,chats,annotated_chats,0 AS priority,'' AS source_id
      FROM counts
    UNION ALL
    SELECT kind,chat_id,node,message_id,at,title,agent,topic,text,status,NULL,NULL,priority,source_id
      FROM highlights
) rows ORDER BY priority,at DESC NULLS LAST,source_id,chat_id,message_id,kind

WITH selected AS MATERIALIZED (
    SELECT source_id,id AS chat_id,node FROM chats WHERE ($project='' OR lower(project_name)=lower($project))
), records AS MATERIALIZED (
    SELECT r.source_id,r.chat_id,r.id,r.revision,r.body,r.rationale,r.effective_state,r.recorded_at
    FROM memory_records r JOIN selected c USING (source_id,chat_id)
    WHERE kind='decision' AND evidence_current AND body IS NOT NULL
), matching AS MATERIALIZED (
    SELECT id,source_id FROM records WHERE position(lower($subject) IN lower(body || ' ' || coalesce(rationale,'')))>0
    ORDER BY recorded_at,source_id,id LIMIT 6
), linked AS (
    SELECT source_id,record_id,min(linked_at) AS linked_at FROM memory_links
    WHERE relation='supersedes' AND target_id IN (SELECT id FROM matching)
    GROUP BY source_id,record_id
), picked AS MATERIALIZED (
    SELECT r.*,l.linked_at
    FROM records r LEFT JOIN linked l ON (l.source_id,l.record_id)=(r.source_id,r.id)
    WHERE l.linked_at IS NOT NULL OR (r.source_id,r.id) IN (SELECT source_id,id FROM matching)
    ORDER BY coalesce(l.linked_at,r.recorded_at),r.source_id,r.id LIMIT 8
), messages_here AS MATERIALIZED (
    SELECT m.source_id,m.chat_id,m.node,m.id,m.created_at,m.ordinal,m.role,m.has_dialogue,m.dialogue_text
    FROM messages m JOIN selected c USING (source_id,chat_id)
), saved AS MATERIALIZED (
    SELECT DISTINCT ON (r.source_id,r.id)
           CASE WHEN r.linked_at IS NULL THEN 'saved_decision' ELSE 'recorded_supersession' END AS kind,
           r.source_id,r.chat_id,m.node,m.id AS message_id,coalesce(r.linked_at,m.created_at) AS at,m.ordinal,
           left(r.body,300) AS text,left(r.rationale,350) AS rationale,r.effective_state AS state
    FROM picked r JOIN evidence e ON (e.source_id,e.record_id,e.revision,e.chat_id)=(r.source_id,r.id,r.revision,r.chat_id)
    JOIN messages_here m ON (m.source_id,m.chat_id,m.id)=(e.source_id,e.chat_id,e.message_id)
    ORDER BY r.source_id,r.id,m.ordinal,m.id
), recorded AS MATERIALIZED (
    SELECT 'recorded_choice' AS kind,f.source_id,f.chat_id,m.node,m.id AS message_id,
           m.created_at AS at,m.ordinal,left(f.statement,300) AS text
    FROM annotation_facts f JOIN selected c USING (source_id,chat_id)
    JOIN messages_here m ON (m.source_id,m.chat_id,m.id)=(f.source_id,f.chat_id,f.message_id)
    WHERE f.facet='choice' AND f.latest AND f.state='current'
      AND position(lower($subject) IN lower(coalesce(f.subject,'') || ' ' || f.statement))>0
    ORDER BY at,f.source_id,f.chat_id,m.ordinal LIMIT 4
), matching_dialogue AS MATERIALIZED (
    SELECT m.source_id,m.chat_id,m.node,m.id AS message_id,m.created_at AS at,m.ordinal,
           left(m.dialogue_text,350) AS text,m.role
    FROM messages_here m
    WHERE m.has_dialogue AND m.role IN ('user','assistant')
      AND position(lower($subject) IN lower(m.dialogue_text))>0
    ORDER BY at,m.source_id,m.chat_id,m.ordinal LIMIT 6
), anchors AS MATERIALIZED (
    SELECT DISTINCT ON (source_id,chat_id) source_id,chat_id,ordinal,at FROM (
        SELECT source_id,chat_id,ordinal,at FROM saved
        UNION ALL SELECT source_id,chat_id,ordinal,at FROM recorded
        UNION ALL SELECT source_id,chat_id,ordinal,at FROM matching_dialogue
    ) items ORDER BY source_id,chat_id,ordinal,at
), replies AS (
    SELECT m.source_id,m.chat_id,m.node,m.id AS message_id,m.created_at AS at,left(m.dialogue_text,350) AS text,m.role
    FROM messages_here m JOIN anchors a USING (source_id,chat_id)
    WHERE m.has_dialogue AND m.role='user' AND m.ordinal>a.ordinal AND m.ordinal<=a.ordinal+16
    ORDER BY at,m.source_id,m.chat_id,m.ordinal LIMIT 5
), artifacts AS (
    SELECT DISTINCT ON (r.source_id,r.chat_id,r.kind,r.key,r.relation,r.repository)
           r.source_id,r.chat_id,r.node,r.message_id,m.created_at AS at,r.kind,r.key,r.relation,r.repository
    FROM references r JOIN anchors a USING (source_id,chat_id)
    JOIN messages_here m ON (m.source_id,m.chat_id,m.id)=(r.source_id,r.chat_id,r.message_id)
    WHERE m.ordinal>a.ordinal AND r.kind IN ('commit','issue','pull_request','file')
    ORDER BY r.source_id,r.chat_id,r.kind,r.key,r.relation,r.repository,m.ordinal,r.message_id
), timeline AS (
    SELECT kind,source_id,chat_id,node,message_id,at,text,rationale,state,NULL::text AS role,
           NULL::text AS relation,NULL::text AS artifact_kind,NULL::text AS artifact_key,NULL::text AS repository FROM saved
    UNION ALL SELECT kind,source_id,chat_id,node,message_id,at,text,NULL,NULL,NULL,NULL,NULL,NULL,NULL FROM recorded
    UNION ALL SELECT 'matching_dialogue',source_id,chat_id,node,message_id,at,text,NULL,NULL,role,NULL,NULL,NULL,NULL FROM matching_dialogue
    UNION ALL SELECT 'later_dialogue',source_id,chat_id,node,message_id,at,text,NULL,NULL,role,NULL,NULL,NULL,NULL FROM replies
    UNION ALL (SELECT 'repository_reference',source_id,chat_id,node,message_id,at,NULL,NULL,NULL,NULL,relation,kind,key,repository
      FROM artifacts ORDER BY at,source_id,chat_id,message_id,kind,key LIMIT 8)
)
SELECT kind,chat_id,node,message_id,at,text,rationale,state,role,relation,artifact_kind,artifact_key,repository
FROM timeline ORDER BY at NULLS LAST,source_id,chat_id,message_id,kind

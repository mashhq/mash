WITH mash_query_nodes AS MATERIALIZED (
    SELECT * FROM mash_analytics_v1.sources
    WHERE group_id=$1 AND node_id IN (SELECT jsonb_array_elements_text($2->'nodes'))
      AND ($2->'selection'->'sources' IS NULL OR $2->'selection'->'sources'='null'::jsonb
           OR instance IN (SELECT jsonb_array_elements_text($2->'selection'->'sources')))
), mash_query_candidate_chats AS NOT MATERIALIZED (
    SELECT c.* FROM mash_analytics_v1.chats c
    WHERE c.group_id=$1
      AND ($2->'selection'->'sources' IS NULL OR $2->'selection'->'sources'='null'::jsonb
           OR c.source_id IN (SELECT jsonb_array_elements_text($2->'selection'->'sources')))
      AND ($2->'selection'->'projects' IS NULL OR $2->'selection'->'projects'='null'::jsonb
           OR EXISTS (SELECT 1 FROM jsonb_array_elements_text($2->'selection'->'projects') project(key)
                      WHERE project.key IN (c.project_key,c.project)))
      AND ($2->'selection'->'agents' IS NULL OR $2->'selection'->'agents'='null'::jsonb
           OR c.agent IN (SELECT jsonb_array_elements_text($2->'selection'->'agents')))
      AND ($2->'selection'->'exporters' IS NULL OR $2->'selection'->'exporters'='null'::jsonb
           OR (c.agent='custom' AND split_part(c.id,':',2) IN
               (SELECT jsonb_array_elements_text($2->'selection'->'exporters'))))
      AND (NOT coalesce(($2->'selection'->>'exclude_subagents')::boolean,false) OR NOT c.is_subagent)
      AND ($2->'selection'->'topics' IS NULL OR $2->'selection'->'topics'='null'::jsonb
           OR EXISTS (SELECT 1 FROM mash_analytics_v1.chat_topics t
                      WHERE (t.group_id,t.node_id,t.chat_id)=(c.group_id,c.node_id,c.id)
                        AND t.topic_id IN (SELECT jsonb_array_elements_text($2->'selection'->'topics'))))
      AND ($2->'selection'->'subjects' IS NULL OR $2->'selection'->'subjects'='null'::jsonb
           OR EXISTS (SELECT 1 FROM mash_analytics_v1.chat_subjects s
                      WHERE (s.group_id,s.node_id,s.chat_id)=(c.group_id,c.node_id,c.id)
                        AND s.subject_id IN (SELECT jsonb_array_elements_text($2->'selection'->'subjects'))))
      AND ($2->'selection'->'chats' IS NULL OR $2->'selection'->'chats'='null'::jsonb
           OR EXISTS (SELECT 1 FROM jsonb_array_elements($2->'selection'->'chats') ref
                      WHERE ref->>'source_id'=c.source_id AND ref->>'chat_id'=c.id))
      AND ($2->'selection'->'turns' IS NULL OR $2->'selection'->'turns'='null'::jsonb
           OR EXISTS (SELECT 1 FROM jsonb_array_elements($2->'selection'->'turns') ref
                      WHERE ref->>'source_id'=c.source_id AND ref->>'chat_id'=c.id))
), mash_query_candidate_messages AS NOT MATERIALIZED (
    SELECT m.* FROM mash_analytics_v1.message_analytics m
    WHERE m.group_id=$1 AND EXISTS (SELECT 1 FROM mash_query_candidate_chats c
                  WHERE (c.group_id,c.node_id,c.id)=(m.group_id,m.node_id,m.chat_id))
      AND ($2->'selection'->'turns' IS NULL OR $2->'selection'->'turns'='null'::jsonb
           OR EXISTS (SELECT 1 FROM jsonb_array_elements($2->'selection'->'turns') ref
                      WHERE ref->>'source_id'=m.source_id AND ref->>'chat_id'=m.chat_id
                        AND ref->>'turn_id'=m.turn_id))
), mash_query_selected_messages AS NOT MATERIALIZED (
    SELECT * FROM mash_query_candidate_messages
    -- One bound per side, on the indexed key. Bounding the timestamp as well
    -- names the same value twice, and the planner multiplies the two
    -- selectivities into an estimate of one row for a short range. An undated
    -- message has key 0 and belongs to no range.
    WHERE ($2->'selection'->>'start' IS NULL OR partition_key>=($2->'selection'->>'start')::bigint)
      AND ($2->'selection'->>'end' IS NULL OR partition_key<($2->'selection'->>'end')::bigint)
      AND (($2->'selection'->>'start' IS NULL AND $2->'selection'->>'end' IS NULL) OR created_at_ms IS NOT NULL)
), mash_query_data_messages AS NOT MATERIALIZED (
    SELECT source_id,id,chat_id,turn_id,ordinal,role,content,dialogue_text,created_at,model_id,requested_model_id,dialogue_characters,has_dialogue,node_id AS node,origin,content_fingerprint,context_parent
    FROM mash_query_selected_messages
), mash_query_data_references AS NOT MATERIALIZED (
    SELECT r.source_id,r.chat_id,r.message_id,r.kind,r.repository,r.key,r.relation,r.node_id AS node
    FROM mash_analytics_v1.references r JOIN mash_query_nodes n USING(group_id,node_id)
    -- With no selection every message is selected. With one, each
    -- reference probes its own message by its stored key (group, machine,
    -- id): written as a condition of the row rather than a join, so the
    -- probe binds the key inside the authorized message view instead of
    -- scanning every message of the machine for every reference.
    WHERE ($2->'selection' IS NULL OR $2->'selection'='null'::jsonb
           OR EXISTS (SELECT 1 FROM mash_query_selected_messages m
                      WHERE (m.group_id,m.node_id,m.id)=(r.group_id,r.node_id,r.message_id)
                        AND m.chat_id=r.chat_id))
), mash_query_date_chat_keys AS MATERIALIZED (
    -- For short periods, find chat membership once from the indexed message
    -- range. A probe per historical chat reads messages outside that range.
    SELECT DISTINCT m.group_id,m.node_id,m.chat_id
    FROM mash_analytics_v1.message_analytics m
    WHERE m.group_id=$1 AND m.created_at_ms IS NOT NULL
      AND m.partition_key>=($2->'selection'->>'start')::bigint
      AND m.partition_key<($2->'selection'->>'end')::bigint
), mash_query_data_chats AS NOT MATERIALIZED (
    SELECT c.source_id,c.id,c.agent,c.title,c.project,c.repository,c.started_at,c.updated_at,c.is_subagent,c.node_id AS node,c.started,c.started_via,c.project_key,c.project_name
    FROM mash_query_candidate_chats c
    WHERE ($2->'selection' IS NULL OR $2->'selection'='null'::jsonb
           OR CASE
               -- A day or month benefits from date-first membership. Keep
               -- first-match probes for wide, open or precisely keyed scopes.
               WHEN ($2->'selection'->>'end')::numeric-($2->'selection'->>'start')::numeric<=31*86400000::numeric
                 AND coalesce($2->'selection'->'chats','null'::jsonb)='null'::jsonb
                 AND coalesce($2->'selection'->'turns','null'::jsonb)='null'::jsonb
               THEN (c.group_id,c.node_id,c.id) IN (SELECT group_id,node_id,chat_id FROM mash_query_date_chat_keys)
               ELSE EXISTS (SELECT 1 FROM mash_analytics_v1.messages m
                      WHERE (m.group_id,m.node_id,m.chat_id)=(c.group_id,c.node_id,c.id)
                        AND ($2->'selection'->>'start' IS NULL OR m.created_at_ms>=($2->'selection'->>'start')::bigint)
                        AND ($2->'selection'->>'end' IS NULL OR m.created_at_ms<($2->'selection'->>'end')::bigint)
                        AND ($2->'selection'->'turns' IS NULL OR $2->'selection'->'turns'='null'::jsonb
                             OR EXISTS (SELECT 1 FROM jsonb_array_elements($2->'selection'->'turns') ref
                                        WHERE ref->>'source_id'=m.source_id AND ref->>'chat_id'=m.chat_id
                                          AND ref->>'turn_id'=m.turn_id))
                      -- Preserve a first-match probe through the canonical chat index.
                      OFFSET 0)
               END)
), mash_query_data_turns AS NOT MATERIALIZED (
    SELECT t.source_id,t.id,t.chat_id,t.revision,t.boundary,t.closed,t.created_at,t.updated_at
    FROM mash_analytics_v1.turns t JOIN mash_query_candidate_chats c
      ON (c.group_id,c.node_id,c.id)=(t.group_id,t.node_id,t.chat_id)
    WHERE t.group_id=$1 AND ($2->'selection' IS NULL OR $2->'selection'='null'::jsonb
           OR EXISTS (SELECT 1 FROM mash_analytics_v1.messages m
                      WHERE (m.group_id,m.node_id,m.turn_id)=(t.group_id,t.node_id,t.id)
                        AND ($2->'selection'->>'start' IS NULL OR m.created_at_ms>=($2->'selection'->>'start')::bigint)
                        AND ($2->'selection'->>'end' IS NULL OR m.created_at_ms<($2->'selection'->>'end')::bigint)
                        AND ($2->'selection'->'turns' IS NULL OR $2->'selection'->'turns'='null'::jsonb
                             OR EXISTS (SELECT 1 FROM jsonb_array_elements($2->'selection'->'turns') ref
                                        WHERE ref->>'source_id'=m.source_id AND ref->>'chat_id'=m.chat_id
                                          AND ref->>'turn_id'=m.turn_id))
                      -- Preserve a first-match probe through the canonical turn index.
                      OFFSET 0))
), mash_query_data_sessions AS NOT MATERIALIZED (
    -- A stored session belongs to the period its start falls in.
    SELECT s.source_id,s.chat_id,s.id,s.ordinal AS session_number,s.started_at,s.ended_at,
           s.active_ms,s.busy_ms,s.messages,s.turns,s.tool_calls,s.node_id AS node
    FROM mash_analytics_v1.chat_sessions s
    WHERE s.group_id=$1 AND EXISTS (SELECT 1 FROM mash_query_candidate_chats c
                  WHERE (c.group_id,c.node_id,c.id)=(s.group_id,s.node_id,s.chat_id))
      AND ($2->'selection'->>'start' IS NULL OR s.started_at_ms>=($2->'selection'->>'start')::bigint)
      AND ($2->'selection'->>'end' IS NULL OR s.started_at_ms<($2->'selection'->>'end')::bigint)
), mash_query_data_activity_spans AS NOT MATERIALIZED (
    -- So does a span: one crossing the period's edge counts whole in the
    -- period it starts in.
    SELECT a.source_id,a.chat_id,a.id,a.kind,a.started_at,a.ended_at,a.duration_ms,a.items,
           a.node_id AS node
    FROM mash_analytics_v1.activity_spans a
    WHERE a.group_id=$1 AND EXISTS (SELECT 1 FROM mash_query_candidate_chats c
                  WHERE (c.group_id,c.node_id,c.id)=(a.group_id,a.node_id,a.chat_id))
      AND ($2->'selection'->>'start' IS NULL OR a.started_at_ms>=($2->'selection'->>'start')::bigint)
      AND ($2->'selection'->>'end' IS NULL OR a.started_at_ms<($2->'selection'->>'end')::bigint)
), mash_query_data_coverage AS NOT MATERIALIZED (
    -- Each selected chat's derived fields: current, stale or missing.
    SELECT x.source_id,x.chat_id,x.field,x.state,x.version,x.current_version,x.node_id AS node
    FROM mash_analytics_v1.coverage x JOIN mash_query_data_chats c
      ON (c.source_id,c.id)=(x.source_id,x.chat_id)
    WHERE x.group_id=$1
), mash_query_evidence AS NOT MATERIALIZED (
    SELECT e.source_id,e.record_id,e.revision,e.chat_id,e.message_id,e.quote
    FROM mash_analytics_v1.evidence e JOIN mash_query_nodes n USING(group_id,node_id)
    WHERE ($2->'selection' IS NULL OR $2->'selection'='null'::jsonb
           OR EXISTS (SELECT 1 FROM mash_query_data_messages m
                      WHERE (m.source_id,m.chat_id,m.id)=(e.source_id,e.chat_id,e.message_id)))
), mash_query_data_memories AS NOT MATERIALIZED (
    SELECT r.source_id,r.id,r.kind,r.scope,r.revision,r.body,r.recorded_at,r.agent,r.machine,r.state,r.review
    FROM mash_analytics_v1.memories r JOIN mash_query_nodes n USING(group_id,node_id)
    WHERE ($2->'selection' IS NULL OR $2->'selection'='null'::jsonb
           OR EXISTS (SELECT 1 FROM mash_query_evidence e
                      WHERE (e.source_id,e.record_id,e.revision)=(r.source_id,r.id,r.revision)))
), mash_query_data_evidence AS NOT MATERIALIZED (
    SELECT e.* FROM mash_query_evidence e JOIN mash_query_data_memories r
      ON (e.source_id,e.record_id,e.revision)=(r.source_id,r.id,r.revision)
), mash_query_data_usage AS NOT MATERIALIZED (
    -- The usage log of the selected machines, by the machine that asked,
    -- within the selected period; other selections do not apply to it.
    SELECT u.source_id,u.id,u.occurred_at,u.operation,u.caller,u.client,u.client_version,
           u.mash_version,u.caller_session,u.query,u.parameters,u.outcome,u.error_kind,
           u.result_count,u.latency_ms,u.node_id AS node,u.call_id
    FROM mash_analytics_v1.usage u JOIN mash_query_nodes n USING(group_id,node_id)
    WHERE ($2->'selection'->>'start' IS NULL
           OR u.occurred_at>=to_timestamp(($2->'selection'->>'start')::bigint/1000.0))
      AND ($2->'selection'->>'end' IS NULL
           OR u.occurred_at<to_timestamp(($2->'selection'->>'end')::bigint/1000.0))
), mash_query_data_usage_results AS NOT MATERIALIZED (
    SELECT r.usage_source_id,r.usage_id,r.position,r.source_id,r.node,r.chat_id,r.message_id,
           r.record_id,r.rank,r.via
    FROM mash_analytics_v1.usage_results r
    JOIN mash_query_data_usage u ON (u.source_id,u.id)=(r.usage_source_id,r.usage_id)
), mash_query_data_usage_client AS NOT MATERIALIZED (
    SELECT u.source_id,u.call_id,u.occurred_at,u.operation,u.diagnostics,u.outcome,
           u.error_kind,u.result_count,u.latency_ms,u.node_id AS node
    FROM mash_analytics_v1.usage_client u JOIN mash_query_nodes n USING(group_id,node_id)
    WHERE ($2->'selection'->>'start' IS NULL
           OR u.occurred_at>=to_timestamp(($2->'selection'->>'start')::bigint/1000.0))
      AND ($2->'selection'->>'end' IS NULL
           OR u.occurred_at<to_timestamp(($2->'selection'->>'end')::bigint/1000.0))
), mash_query_data_usage_client_results AS NOT MATERIALIZED (
    SELECT r.usage_source_id,r.call_id,r.position,r.source_id,r.node,r.chat_id,r.record_id
    FROM mash_analytics_v1.usage_client_results r
    JOIN mash_query_data_usage_client u ON (u.source_id,u.call_id)=(r.usage_source_id,r.call_id)
    JOIN mash_query_nodes n ON n.instance=r.source_id
), mash_query_data_memory_records AS NOT MATERIALIZED (
    -- A selection keeps the records saved in its chats: those whose saving
    -- chat has a selected message.
    SELECT r.source_id,r.id,r.kind,r.scope,r.revision,r.body,r.recorded_at,r.state,r.review,r.decided_by,
           r.scope_kind,r.project,r.rationale,r.effective_at,r.ended_at,r.first_saved_at,
           r.evidence_current,r.conflicted,r.chat_id,r.agent,r.machine,
           r.review_action,r.reviewed_at,r.effective_state,r.effective_review,r.project_key,r.project_name
    FROM mash_analytics_v1.memory_records r JOIN mash_query_nodes n USING(group_id,node_id)
    WHERE ($2->'selection' IS NULL OR $2->'selection'='null'::jsonb
           OR EXISTS (SELECT 1 FROM mash_query_data_messages m
                      WHERE (m.source_id,m.chat_id)=(r.source_id,r.chat_id)))
), mash_query_data_memory_events AS NOT MATERIALIZED (
    SELECT e.source_id,e.record_id,e.occurred_at,e.event,e.revision,e.chat_id,e.agent,e.machine,e.related_id
    FROM mash_analytics_v1.memory_events e JOIN mash_query_nodes n USING(group_id,node_id)
    WHERE ($2->'selection' IS NULL OR $2->'selection'='null'::jsonb
           OR EXISTS (SELECT 1 FROM mash_query_data_memory_records r
                      WHERE (r.source_id,r.id)=(e.source_id,e.record_id)))
), mash_query_data_memory_links AS NOT MATERIALIZED (
    SELECT l.source_id,l.record_id,l.target_id,l.relation,l.linked_at,l.machine
    FROM mash_analytics_v1.memory_links l JOIN mash_query_nodes n USING(group_id,node_id)
    WHERE ($2->'selection' IS NULL OR $2->'selection'='null'::jsonb
           OR EXISTS (SELECT 1 FROM mash_query_data_memory_records r
                      WHERE (r.source_id,r.id)=(l.source_id,l.record_id)))
), mash_query_data_memory_reviews AS NOT MATERIALIZED (
    SELECT d.source_id,d.record_id,d.revision,d.action,d.reviewed_at,d.via,d.reviewer_machine,
           d.related_id,d.applies,d.machine,d.related_machine
    FROM mash_analytics_v1.memory_reviews d JOIN mash_query_nodes n USING(group_id,node_id)
    WHERE ($2->'selection' IS NULL OR $2->'selection'='null'::jsonb
           OR EXISTS (SELECT 1 FROM mash_query_data_memory_records r
                      WHERE (r.source_id,r.id)=(d.source_id,d.record_id)))
), mash_query_data_memory_reads AS NOT MATERIALIZED (
    -- Reads the selected machines made of records the selected machines
    -- hold, within the selected period; like the usage log they come from,
    -- other selections do not apply.
    SELECT r.usage_source_id,r.usage_id,r.source_id,r.record_id,r.machine,r.read_at,r.tool,r.asked,
           r.opened,r.agent,r.chat_id,r.node_id AS node
    FROM mash_analytics_v1.memory_reads r JOIN mash_query_nodes n USING(group_id,node_id)
    WHERE r.source_id IN (SELECT instance FROM mash_query_nodes)
      AND ($2->'selection'->>'start' IS NULL
           OR r.read_at>=to_timestamp(($2->'selection'->>'start')::bigint/1000.0))
      AND ($2->'selection'->>'end' IS NULL
           OR r.read_at<to_timestamp(($2->'selection'->>'end')::bigint/1000.0))
), mash_query_data_memory_misses AS NOT MATERIALIZED (
    SELECT m.usage_source_id,m.usage_id,m.read_at,m.tool,m.asked,m.queried,m.scope_kind,m.project,
           m.agent,m.chat_id,m.node_id AS node,m.project_key,m.project_name
    FROM mash_analytics_v1.memory_misses m JOIN mash_query_nodes n USING(group_id,node_id)
    WHERE ($2->'selection'->>'start' IS NULL
           OR m.read_at>=to_timestamp(($2->'selection'->>'start')::bigint/1000.0))
      AND ($2->'selection'->>'end' IS NULL
           OR m.read_at<to_timestamp(($2->'selection'->>'end')::bigint/1000.0))
), mash_query_data_annotations AS NOT MATERIALIZED (
    -- The annotations of the selected chats, whatever their state.
    SELECT a.source_id,a.chat_id,a.annotator,a.annotator_version::bigint,a.model,a.input_digest,
           a.state,a.latest,a.source,a.reason,a.run_id,a.written_at,a.goal,a.outcome,
           a.friction_count,a.choice_count,a.input_tokens,a.output_tokens,a.node_id AS node
    FROM mash_analytics_v1.annotations a JOIN mash_query_data_chats c
      ON (c.source_id,c.id)=(a.source_id,a.chat_id)
), mash_query_data_annotation_facts AS NOT MATERIALIZED (
    SELECT f.source_id,f.chat_id,f.annotator,f.annotator_version::bigint,f.model,f.state,f.latest,
           f.written_at,f.ordinal::bigint,f.facet,f.value,f.subject,f.statement,f.message_id,f.quote,
           f.source,f.sources,f.node_id AS node
    FROM mash_analytics_v1.annotation_facts f JOIN mash_query_data_chats c
      ON (c.source_id,c.id)=(f.source_id,f.chat_id)
), mash_query_data_chapter_notes AS NOT MATERIALIZED (
    SELECT n.source_id,n.chat_id,n.chapter,n.last_ordinal,n.messages,
           n.annotator_version::bigint,n.model,n.status,n.reason,n.written_at,n.ordinal::bigint,
           n.item,n.kind,n.value,n.subject,n.statement,n.message_id,n.cited_by,n.quote,
           n.node_id AS node
    FROM mash_analytics_v1.chapter_notes n JOIN mash_query_data_chats c
      ON (c.source_id,c.id)=(n.source_id,n.chat_id)
), mash_query_data_chat_summaries AS NOT MATERIALIZED (
    SELECT s.source_id,s.chat_id,s.written_at,s.ordinal::bigint,s.statement,s.sources,
           s.node_id AS node
    FROM mash_analytics_v1.chat_summaries s JOIN mash_query_data_chats c
      ON (c.source_id,c.id)=(s.source_id,s.chat_id)
), mash_query_topic_chat_keys AS MATERIALIZED (
    -- Resolve the authorized chat selection once before probing each turn.
    -- Keep only keys; message text and vectors stay in their restricted views.
    SELECT source_id,id FROM mash_query_data_chats
), mash_query_dialogue_inputs AS NOT MATERIALIZED (
    -- A turn is indivisible topic evidence. A narrower time/message scope
    -- includes it only when every contributing dialogue message is selected;
    -- it never borrows terms or a vector from excluded messages of that turn.
    SELECT d.* FROM mash_analytics_v1.topic_dialogue d
    JOIN mash_query_topic_chat_keys c ON(c.source_id,c.id)=(d.source_id,d.chat_id)
    WHERE NOT EXISTS(SELECT 1 FROM unnest(d.message_ids) AS contributing(message_id)
        WHERE NOT EXISTS(SELECT 1 FROM mash_query_selected_messages m
            WHERE(m.node_id,m.chat_id,m.id)=(d.node_id,d.chat_id,contributing.message_id)
              AND ($2->'selection'->>'text' IS DISTINCT FROM 'user' OR m.role='user')
            -- Preserve a first-match identity probe. Flattening this EXISTS
            -- can scan a chat's messages and test the ID only after the join.
            OFFSET 0))
), mash_query_dialogue_keys AS MATERIALIZED (
    -- Evaluate the complete-turn selection once. Inlining this authorized
    -- selection into the ancestor join repeats its message/chat probes for
    -- every member. Keep only keys here, not another copy of terms/vectors.
    SELECT node_id,chat_id,turn_id FROM mash_query_dialogue_inputs
), mash_query_topic_members AS MATERIALIZED (
    SELECT d.node_id,d.source_id,d.chat_id,d.turn_id,d.message_ids,d.topic_id,
           d.terms,d.ancestor_id,d.level,d.parent_id
    FROM mash_query_dialogue_keys selected
    CROSS JOIN LATERAL (
        -- Bind this complete turn's identity inside the restricted view
        -- before expanding its ancestors. Flattening the lookup can compare
        -- every authorized member with every selected key instead.
        SELECT member.* FROM mash_analytics_v1.dialogue_topic_members member
        WHERE(member.node_id,member.chat_id,member.turn_id)=
             (selected.node_id,selected.chat_id,selected.turn_id)
        OFFSET 0
    ) d
), mash_query_topic_labels AS MATERIALIZED (
    SELECT ancestor_id AS topic_id,string_agg(word,' · ' ORDER BY score DESC,word) AS title
    FROM (
        SELECT topic_id,word,score,row_number() OVER(PARTITION BY topic_id ORDER BY score DESC,word) AS rank
        FROM (
            SELECT topic_id,word,frequency/total * ln(1.0+average/all_frequency) AS score
            FROM (
                SELECT topic_id,word,frequency,
                       sum(frequency) OVER(PARTITION BY topic_id) AS total,
                       sum(frequency) OVER(PARTITION BY word) AS all_frequency,
                       sum(frequency) OVER()/greatest(1,(SELECT count(DISTINCT ancestor_id) FROM mash_query_topic_members)) AS average
                FROM (SELECT d.ancestor_id AS topic_id,word,count(*)::numeric AS frequency
                      FROM mash_query_topic_members d CROSS JOIN LATERAL unnest(d.terms) word
                      GROUP BY d.ancestor_id,word) counts
            ) frequencies
        ) scores
    ) ranked JOIN (SELECT DISTINCT ancestor_id FROM mash_query_topic_members) ids ON ids.ancestor_id=ranked.topic_id
    WHERE rank<=3 GROUP BY ancestor_id
), mash_query_data_topic_phrases AS NOT MATERIALIZED (
    SELECT p.source_id,p.chat_id,p.phrase,p.topic_id,p.similarity,p.added_at,p.node_id AS node
    FROM mash_analytics_v1.topic_phrases p JOIN mash_query_data_chats c
      ON (c.source_id,c.id)=(p.source_id,p.chat_id)
), mash_query_data_chat_topics AS NOT MATERIALIZED (
    SELECT d.source_id,d.chat_id,d.level,d.ancestor_id AS topic_id,l.title,d.parent_id,
           (d.parent_id IS NULL) AS top,count(*) AS phrases,d.node_id AS node
    FROM mash_query_topic_members d LEFT JOIN mash_query_topic_labels l ON l.topic_id=d.ancestor_id
    GROUP BY d.source_id,d.chat_id,d.level,d.ancestor_id,l.title,d.parent_id,d.node_id
    UNION ALL
    SELECT t.source_id,t.chat_id,t.level,t.topic_id,
           CASE WHEN raw.name_complete AND NOT EXISTS(SELECT 1 FROM unnest(raw.named_from) k
                WHERE NOT EXISTS(SELECT 1 FROM mash_query_data_chats selected
                    WHERE(selected.node,selected.id)=(split_part(k,chr(31),1),substr(k,strpos(k,chr(31))+1)))) THEN t.title END,
           t.parent_id,t.top,t.phrases,t.node_id AS node
    FROM mash_analytics_v1.chat_topics t JOIN mash_query_data_chats c
      ON (c.source_id,c.id)=(t.source_id,t.chat_id)
    JOIN mash_analytics_v1.topic_metadata raw ON raw.topic_id=t.topic_id
    WHERE NOT raw.dialogue
), mash_query_data_topics AS NOT MATERIALIZED (
    -- The topics of the selected chats, counted over them alone.
    SELECT t.topic_id,t.level,t.parent_id,
           CASE WHEN raw.dialogue THEN l.title
                WHEN safe.named THEN t.title END AS title,
           CASE WHEN raw.dialogue THEN 'Dialogue about '||l.title||'.'
                WHEN safe.named THEN t.description END AS description,
           t.top,s.chats,s.phrases,t.written_at
    FROM mash_analytics_v1.topics t
    JOIN (SELECT topic_id,count(*) AS chats,sum(phrases)::bigint AS phrases
          FROM mash_query_data_chat_topics GROUP BY topic_id) s USING (topic_id)
    JOIN mash_analytics_v1.topic_metadata raw USING(topic_id)
    LEFT JOIN mash_query_topic_labels l USING(topic_id)
    CROSS JOIN LATERAL(SELECT raw.name_complete AND NOT EXISTS(SELECT 1 FROM unnest(raw.named_from) k
        WHERE NOT EXISTS(SELECT 1 FROM mash_query_data_chats selected
            WHERE(selected.node,selected.id)=(split_part(k,chr(31),1),substr(k,strpos(k,chr(31))+1)))) AS named) safe
), mash_query_data_subject_mentions AS NOT MATERIALIZED (
    SELECT p.source_id,p.chat_id,p.variant,p.subject_id,p.subject,p.similarity,p.added_at,
           p.node_id AS node
    FROM mash_analytics_v1.subject_mentions p JOIN mash_query_data_chats c
      ON (c.source_id,c.id)=(p.source_id,p.chat_id)
), mash_query_data_chat_subjects AS NOT MATERIALIZED (
    SELECT s.source_id,s.chat_id,s.subject_id,s.subject,s.variants,s.mentions,s.node_id AS node
    FROM mash_analytics_v1.chat_subjects s JOIN mash_query_data_chats c
      ON (c.source_id,c.id)=(s.source_id,s.chat_id)
), mash_query_data_subjects AS NOT MATERIALIZED (
    -- The subjects of the selected chats, counted over them alone.
    SELECT t.subject_id,t.subject,t.description,s.chats,s.mentions,v.variants,t.written_at
    FROM (SELECT subject_id,count(*) AS chats,sum(mentions)::bigint AS mentions
          FROM mash_query_data_chat_subjects GROUP BY subject_id) s
    JOIN mash_analytics_v1.subjects t USING (subject_id)
    JOIN (SELECT subject_id,string_agg(DISTINCT variant,' | ' ORDER BY variant) AS variants
          FROM mash_query_data_subject_mentions WHERE subject_id IS NOT NULL
          GROUP BY subject_id) v USING (subject_id)
), mash_query_data_annotation_runs AS NOT MATERIALIZED (
    -- The runs the selected machines asked for, started in the selected
    -- period; other selections do not apply to them.
    SELECT r.source_id,r.id,r.annotator,r.annotator_version::bigint,r.model,r.service,
           r.requested_by,r.state,r.started_at,r.finished_at,r.chats_planned,r.chats_done,
           r.chats_failed,r.chats_excluded,r.estimated_input_tokens,r.estimated_output_tokens,
           r.estimated_cost_usd,r.input_tokens,r.output_tokens,r.cost_usd,r.chapters_planned,
           r.chapters_done,r.node_id AS node
    FROM mash_analytics_v1.annotation_runs r JOIN mash_query_nodes n USING(group_id,node_id)
    WHERE ($2->'selection'->>'start' IS NULL
           OR r.started_at>=to_timestamp(($2->'selection'->>'start')::bigint/1000.0))
      AND ($2->'selection'->>'end' IS NULL
           OR r.started_at<to_timestamp(($2->'selection'->>'end')::bigint/1000.0))
), mash_query_data_sources AS NOT MATERIALIZED (
    -- A head keeps its stored key names; see history::head::Head.
    SELECT instance AS id,node_id AS node,revision,record_revision::text,1::bigint AS schema_version,
           CASE head->'source_silver'->>'completeness'
             WHEN 'complete' THEN 'complete'
             WHEN 'pending' THEN 'partial'
             WHEN 'incomplete' THEN 'partial'
             ELSE 'unknown' END AS coverage
    FROM mash_query_nodes
), mash_query_data_graph_edges AS NOT MATERIALIZED (
    -- The links Mash already stores between what the graph explorer draws,
    -- one row per pair and kind of link, read from the scoped relations
    -- above, so the selection, the machines and forgetting apply alike. A
    -- node is (kind, scope, key): scope is the machine for chats, chapters
    -- and memories, the repository for commits and files, and empty for the
    -- rest. Evidence is the chat and message a link rests on, where it has
    -- one.
    SELECT 'in_project'::text AS relation,NULL::text AS detail,
           'chat'::text AS from_kind,c.node AS from_scope,c.id AS from_key,
           'project'::text AS to_kind,''::text AS to_scope,c.project_key AS to_key,
           c.source_id,c.id AS chat_id,NULL::text AS message_id,c.started_at AS at,c.node
    FROM mash_query_data_chats c WHERE c.project_key IS NOT NULL
    UNION ALL
    SELECT 'chapter_of',NULL,'chapter',n.node,n.chapter,'chat',n.node,n.chat_id,
           n.source_id,n.chat_id,n.chapter,min(n.written_at),n.node
    FROM mash_query_data_chapter_notes n
    GROUP BY n.node,n.source_id,n.chat_id,n.chapter
    UNION ALL
    SELECT 'choice',min(n.value),'chapter',n.node,n.chapter,'subject','',s.subject_id,
           n.source_id,n.chat_id,min(n.message_id),min(n.written_at),n.node
    FROM mash_query_data_chapter_notes n
    JOIN mash_query_data_subject_mentions s
      ON (s.source_id,s.chat_id,s.variant)=(n.source_id,n.chat_id,n.subject)
    WHERE n.kind='choice' AND s.subject_id IS NOT NULL
    GROUP BY n.node,n.source_id,n.chat_id,n.chapter,s.subject_id
    UNION ALL
    SELECT 'choice',min(f.value),'chat',s.node,s.chat_id,'subject','',s.subject_id,
           s.source_id,s.chat_id,min(f.message_id),min(f.written_at),s.node
    FROM mash_query_data_subject_mentions s
    LEFT JOIN mash_query_data_annotation_facts f
      ON (f.source_id,f.chat_id,f.subject)=(s.source_id,s.chat_id,s.variant)
     AND f.facet='choice' AND f.latest
    WHERE s.subject_id IS NOT NULL
    GROUP BY s.node,s.source_id,s.chat_id,s.subject_id
    UNION ALL
    SELECT 'references',
           CASE min(CASE r.relation WHEN 'made' THEN 0 WHEN 'edited' THEN 1 WHEN 'read' THEN 2 ELSE 3 END)
             WHEN 0 THEN 'made' WHEN 1 THEN 'edited' WHEN 2 THEN 'read' ELSE 'mentioned' END,
           'chat',r.node,r.chat_id,r.kind,
           CASE WHEN r.kind IN ('commit','file') THEN coalesce(r.repository,'') ELSE '' END,r.key,
           r.source_id,r.chat_id,min(r.message_id),NULL::timestamptz,r.node
    -- Not joined to chats: a nested loop over every reference costs
    -- seconds. Join chats on chat_id for a time.
    FROM mash_query_data_references r
    GROUP BY r.node,r.source_id,r.chat_id,r.kind,
             CASE WHEN r.kind IN ('commit','file') THEN coalesce(r.repository,'') ELSE '' END,r.key
    UNION ALL
    SELECT 'in_topic',NULL,'chat',p.node_id,p.chat_id,'topic','',p.topic_id,
           p.source_id,p.chat_id,min(p.message_ids[1]),NULL::timestamptz,p.node_id
    FROM mash_query_topic_members p WHERE p.level=0
    GROUP BY p.node_id,p.source_id,p.chat_id,p.topic_id
    UNION ALL
    SELECT 'in_topic',min(p.phrase),'chat',p.node,p.chat_id,'topic','',p.topic_id,
           p.source_id,p.chat_id,min(f.message_id),min(p.added_at),p.node
    FROM mash_query_data_topic_phrases p
    LEFT JOIN mash_query_data_annotation_facts f
      ON (f.source_id,f.chat_id,f.subject)=(p.source_id,p.chat_id,p.phrase)
     AND f.facet='topic' AND f.latest
    WHERE p.topic_id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM mash_analytics_v1.topic_metadata t WHERE t.topic_id=p.topic_id AND t.dialogue)
    GROUP BY p.node,p.source_id,p.chat_id,p.topic_id
    UNION ALL
    SELECT 'within',NULL,'topic','',t.topic_id,'topic','',t.parent_id,
           NULL,NULL,NULL,t.written_at,NULL
    FROM mash_query_data_topics t WHERE t.parent_id IS NOT NULL
    UNION ALL
    SELECT 'cites',NULL,'memory',n.node_id,e.record_id,'chat',n.node_id,e.chat_id,
           e.source_id,e.chat_id,min(e.message_id),NULL,n.node_id
    FROM mash_query_data_evidence e JOIN mash_query_nodes n ON n.instance=e.source_id
    GROUP BY n.node_id,e.source_id,e.record_id,e.chat_id
    UNION ALL
    SELECT l.relation,NULL,'memory',n.node_id,l.record_id,'memory',n.node_id,l.target_id,
           NULL,NULL,NULL,l.linked_at,n.node_id
    FROM mash_query_data_memory_links l JOIN mash_query_nodes n ON n.instance=l.source_id
), mash_query_data_graph_nodes AS NOT MATERIALIZED (
    -- What the graph explorer shows of each node it can draw: a label, a
    -- line of detail, the topic level, the selected chats under it (for a
    -- node chats share), its friction moments (for a chat or a chapter) and
    -- a time, for the selected chats and records.
    SELECT 'project'::text AS kind,''::text AS scope,c.project_key AS key,
           max(c.project_name) AS label,NULL::text AS detail,NULL::bigint AS level,
           count(*)::bigint AS chats,NULL::bigint AS friction,max(c.updated_at) AS at
    FROM mash_query_data_chats c WHERE c.project_key IS NOT NULL GROUP BY c.project_key
    UNION ALL
    SELECT 'chat',c.node,c.id,c.title,c.agent,NULL,NULL,
           (SELECT max(a.friction_count) FROM mash_query_data_annotations a
            WHERE (a.source_id,a.chat_id)=(c.source_id,c.id) AND a.latest),c.started_at
    FROM mash_query_data_chats c
    UNION ALL
    SELECT 'chapter',n.node,n.chapter,
           (array_agg(n.statement ORDER BY n.ordinal) FILTER (WHERE n.kind='sentence'))[1],
           min(c.title),NULL,NULL,count(*) FILTER (WHERE n.kind='friction'),min(n.written_at)
    FROM mash_query_data_chapter_notes n
    JOIN mash_query_data_chats c ON (c.source_id,c.id)=(n.source_id,n.chat_id)
    GROUP BY n.node,n.chapter
    UNION ALL
    SELECT 'topic','',t.topic_id,t.title,t.description,t.level,t.chats,NULL,t.written_at
    FROM mash_query_data_topics t
    UNION ALL
    SELECT 'subject','',s.subject_id,s.subject,s.variants,NULL,s.chats,NULL,s.written_at
    FROM mash_query_data_subjects s
    UNION ALL
    SELECT r.kind,CASE WHEN r.kind IN ('commit','file') THEN coalesce(r.repository,'') ELSE '' END,
           r.key,r.key,
           CASE WHEN r.kind IN ('commit','file') THEN min(r.repository) END,NULL,
           count(DISTINCT (r.source_id,r.chat_id))::bigint,NULL,NULL::timestamptz
    FROM mash_query_data_references r
    GROUP BY r.kind,CASE WHEN r.kind IN ('commit','file') THEN coalesce(r.repository,'') ELSE '' END,r.key
    UNION ALL
    SELECT 'memory',n.node_id,r.id,r.body,r.kind || ' ' || coalesce(r.effective_state,r.state),
           NULL,NULL,NULL,r.recorded_at
    FROM mash_query_data_memory_records r JOIN mash_query_nodes n ON n.instance=r.source_id
)

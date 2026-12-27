-- Remove annotation: the chapter and chat annotation passes, the topic
-- hierarchy they fed, and every table and analytics view that existed only
-- for them. James ruled the removal on 2026-12-26; the data was archived
-- first (a verified pg_dump of the fifteen tables and their views lives
-- outside the database), so this migration drops schema, not the record.
-- Chapter boundaries stay: segmentation is a separate rule and its tables
-- are untouched. Coverage keeps its four derived fields (sessions,
-- activity_spans, programs, references) and loses the annotated ones.
SET lock_timeout = '10s';
SET statement_timeout = '60s';
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '62' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- The coverage view is rebuilt without its annotated fields, so it is
-- dropped and recreated rather than dropped with the family.
DROP VIEW mash_analytics_v1.coverage;
DROP VIEW mash_analytics_v1.annotation_coverage;
CREATE VIEW mash_analytics_v1.coverage WITH (security_barrier=true) AS
SELECT c.group_id,c.node_id,machine.instance AS source_id,c.id AS chat_id,f.field,
       CASE WHEN f.version=0 THEN 'missing' WHEN f.version<d.version THEN 'stale' ELSE 'current' END AS state,
       f.version,d.version AS current_version
FROM mash.chats c
JOIN mash.machines machine USING(group_id,node_id)
CROSS JOIN LATERAL (VALUES ('sessions',c.sessions_version),('activity_spans',c.spans_version),
                           ('programs',c.programs_version),('references',c.references_version)) f(field,version)
JOIN mash.derivation_versions d ON d.name=f.field
WHERE c.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND c.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones forgotten
                  WHERE (forgotten.group_id,forgotten.node_id,forgotten.chat_id)=(c.group_id,c.node_id,c.id));
GRANT SELECT ON mash_analytics_v1.coverage TO mash_analytics_reader;

-- The annotation family's analytics views, dependents first.
DROP VIEW mash_analytics_v1.topic_state;
DROP VIEW mash_analytics_v1.topics;
DROP VIEW mash_analytics_v1.topic_metadata;
DROP VIEW mash_analytics_v1.chat_topics;
DROP VIEW mash_analytics_v1.dialogue_topic_members;
DROP VIEW mash_analytics_v1.topic_phrases;
DROP VIEW mash_analytics_v1.topic_dialogue;
DROP VIEW mash_analytics_v1.chat_subjects;
DROP VIEW mash_analytics_v1.subjects;
DROP VIEW mash_analytics_v1.subject_mentions;
DROP VIEW mash_analytics_v1.chat_summaries;
DROP VIEW mash_analytics_v1.chapter_notes;
DROP VIEW mash_analytics_v1.annotation_facts;
DROP VIEW mash_analytics_v1.annotations;
DROP VIEW mash_analytics_v1.annotation_runs;

-- The fifteen tables. Their only foreign keys point at mash.machines or at
-- each other, so they drop in any order.
DROP TABLE mash.chat_annotation_facts;
DROP TABLE mash.chapter_note_items;
DROP TABLE mash.chapter_summary_sentences;
DROP TABLE mash.chapter_notes;
DROP TABLE mash.chat_annotations;
DROP TABLE mash.annotation_exclusions;
DROP TABLE mash.annotation_inflight;
DROP TABLE mash.annotation_operations;
DROP TABLE mash.annotation_runs;
DROP TABLE mash.background_annotation;
DROP TABLE mash.topic_mappings;
DROP TABLE mash.topic_dialogue;
DROP TABLE mash.topic_phrases;
DROP TABLE mash.topics;
DROP TABLE mash.topic_hierarchies;

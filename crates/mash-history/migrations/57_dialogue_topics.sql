-- Schema 57: one dialogue-owned topic hierarchy. Annotation phrases refine
-- the same IDs; choice subjects keep their existing independent facet.
-- Canonical history and search vectors are unchanged.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '57' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

ALTER TABLE mash.topic_hierarchies ADD COLUMN generation bigint NOT NULL DEFAULT 0 CHECK(generation>=0),
    ADD COLUMN dialogue_certificate jsonb;
ALTER TABLE mash.topics ADD COLUMN representation text NOT NULL DEFAULT 'model'
    CHECK(representation IN ('keywords','annotation','model','person')),
    ADD COLUMN grouping_recipe text;

CREATE TABLE mash.topic_dialogue (
    group_id text NOT NULL,node_id text NOT NULL,chat_id text NOT NULL,turn_id text NOT NULL,
    revision text NOT NULL,message_ids text[] NOT NULL CHECK(cardinality(message_ids)>0),
    fingerprint text NOT NULL,recipe text NOT NULL,vector real[] NOT NULL,
    topic_id text,similarity real,terms text[] NOT NULL,generation bigint NOT NULL,
    PRIMARY KEY(group_id,node_id,chat_id,turn_id),
    FOREIGN KEY(group_id,node_id) REFERENCES mash.machines(group_id,node_id) ON DELETE CASCADE,
    CHECK((topic_id IS NULL)=(similarity IS NULL))
);
CREATE INDEX topic_dialogue_topic ON mash.topic_dialogue(group_id,topic_id);
CREATE TABLE mash.topic_mappings (
    group_id text NOT NULL,generation bigint NOT NULL,previous_id text NOT NULL,current_id text,
    disposition text NOT NULL CHECK(disposition IN ('exact','retained','merged','split','ambiguous','unresolved')),
    UNIQUE NULLS NOT DISTINCT(group_id,generation,previous_id,current_id)
);
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.topic_dialogue
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.topic_mappings
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

-- The restricted reader receives only canonical, live, source-scoped members.
-- No global centroid or opaque model name is exposed by this evidence view.
CREATE VIEW mash_analytics_v1.topic_dialogue WITH(security_barrier=true) AS
SELECT d.group_id,d.node_id,m.instance AS source_id,d.chat_id,d.turn_id,d.message_ids,
       d.topic_id,d.similarity::double precision AS similarity,d.terms,d.vector,d.generation
FROM mash.topic_dialogue d
JOIN mash.machines m USING(group_id,node_id)
JOIN mash.chats c ON(c.group_id,c.node_id,c.id)=(d.group_id,d.node_id,d.chat_id)
JOIN mash.turns turn ON(turn.group_id,turn.node_id,turn.chat_id,turn.id)=(d.group_id,d.node_id,d.chat_id,d.turn_id)
WHERE d.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND d.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND turn.revision=d.revision
  AND NOT EXISTS(SELECT 1 FROM mash.tombstones f WHERE(f.group_id,f.node_id,f.chat_id)=(d.group_id,d.node_id,d.chat_id));
GRANT SELECT ON mash_analytics_v1.topic_dialogue TO mash_analytics_reader;

-- Expand canonical membership through ancestors, without multiplying a turn
-- that has more than one annotation phrase.
CREATE VIEW mash_analytics_v1.dialogue_topic_members WITH(security_barrier=true) AS
SELECT d.*,t.id AS ancestor_id,t.level::bigint AS level,t.parent_id
FROM mash_analytics_v1.topic_dialogue d
JOIN mash.topics t0 ON(t0.group_id,t0.id)=(d.group_id,d.topic_id)
LEFT JOIN mash.topics t1 ON(t1.group_id,t1.id)=(t0.group_id,t0.parent_id)
LEFT JOIN mash.topics t2 ON(t2.group_id,t2.id)=(t1.group_id,t1.parent_id)
CROSS JOIN LATERAL(VALUES(t0.id),(t1.id),(t2.id)) a(id)
JOIN mash.topics t ON(t.group_id,t.id)=(d.group_id,a.id);
GRANT SELECT ON mash_analytics_v1.dialogue_topic_members TO mash_analytics_reader;

-- Naming provenance is readable only for topics having authorized descendants;
-- scope.sql intersects the contributing chat keys again with the selection.
CREATE VIEW mash_analytics_v1.topic_metadata WITH(security_barrier=true) AS
SELECT t.id AS topic_id,
       ARRAY(SELECT k FROM unnest(t.named_from) k WHERE split_part(k,chr(31),1)=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])) AS named_from,
       NOT EXISTS(SELECT 1 FROM unnest(t.named_from) k WHERE split_part(k,chr(31),1)<>ALL((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])) AS name_complete,
       h.dialogue_certificate IS NOT NULL AS dialogue,
       t.representation,t.grouping_recipe,h.generation
FROM mash.topics t JOIN mash.topic_hierarchies h ON(h.group_id,h.kind)=(t.group_id,t.kind)
WHERE t.kind='topic' AND t.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND EXISTS(SELECT 1 FROM mash_analytics_v1.chat_topics c WHERE(c.group_id,c.topic_id)=(t.group_id,t.id));
GRANT SELECT ON mash_analytics_v1.topic_metadata TO mash_analytics_reader;

CREATE VIEW mash_analytics_v1.topic_state WITH(security_barrier=true) AS
SELECT generation,recipe,dialogue_certificate->>'canonical' AS canonical
FROM mash.topic_hierarchies
WHERE kind='topic' AND group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope());
GRANT SELECT ON mash_analytics_v1.topic_state TO mash_analytics_reader;

CREATE OR REPLACE VIEW mash_analytics_v1.chat_topics WITH(security_barrier=true) AS
SELECT d.group_id,d.node_id,d.source_id,d.chat_id,d.level,d.ancestor_id AS topic_id,
       NULL::text AS title,d.parent_id,(d.parent_id IS NULL) AS top,count(*) AS phrases
FROM mash_analytics_v1.dialogue_topic_members d
GROUP BY d.group_id,d.node_id,d.source_id,d.chat_id,d.level,d.ancestor_id,d.parent_id
UNION ALL
SELECT p.group_id,p.node_id,p.source_id,p.chat_id,t.level::bigint,t.id,
       CASE WHEN NOT EXISTS(SELECT 1 FROM unnest(t.named_from) k
              WHERE split_part(k,chr(31),1)<>ALL((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])) THEN t.title END,
       t.parent_id,(t.parent_id IS NULL),count(*)
FROM mash_analytics_v1.topic_phrases p
JOIN mash.topics t0 ON(t0.group_id,t0.id)=(p.group_id,p.topic_id)
LEFT JOIN mash.topics t1 ON(t1.group_id,t1.id)=(t0.group_id,t0.parent_id)
LEFT JOIN mash.topics t2 ON(t2.group_id,t2.id)=(t1.group_id,t1.parent_id)
CROSS JOIN LATERAL(VALUES(t0.id),(t1.id),(t2.id)) a(id)
JOIN mash.topics t ON(t.group_id,t.id)=(p.group_id,a.id)
WHERE NOT EXISTS(SELECT 1 FROM mash.topic_hierarchies h WHERE h.group_id=p.group_id AND h.kind='topic' AND h.dialogue_certificate IS NOT NULL)
GROUP BY p.group_id,p.node_id,p.source_id,p.chat_id,t.level,t.id,t.title,t.named_from,t.parent_id;

CREATE OR REPLACE VIEW mash_analytics_v1.topics WITH(security_barrier=true) AS
SELECT t.group_id,t.id AS topic_id,t.level::bigint AS level,t.parent_id,
       CASE WHEN h.dialogue_certificate IS NOT NULL THEN labels.title
            WHEN NOT EXISTS(SELECT 1 FROM unnest(t.named_from) k WHERE split_part(k,chr(31),1)<>ALL((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])) THEN t.title END AS title,
       CASE WHEN h.dialogue_certificate IS NOT NULL THEN 'Dialogue about '||labels.title||'.'
            WHEN NOT EXISTS(SELECT 1 FROM unnest(t.named_from) k WHERE split_part(k,chr(31),1)<>ALL((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])) THEN t.description END AS description,
       (t.parent_id IS NULL) AS top,s.chats,s.phrases,to_timestamp(t.written_at/1000.0) AS written_at
FROM mash.topics t
JOIN mash.topic_hierarchies h ON(h.group_id,h.kind)=(t.group_id,'topic')
JOIN LATERAL(SELECT count(*) AS chats,coalesce(sum(x.phrases),0)::bigint AS phrases
             FROM mash_analytics_v1.chat_topics x WHERE(x.group_id,x.topic_id)=(t.group_id,t.id)) s ON s.chats>0
LEFT JOIN LATERAL(SELECT string_agg(word,' · ' ORDER BY frequency DESC,word) AS title FROM(
    SELECT word,count(*) AS frequency FROM mash_analytics_v1.dialogue_topic_members d CROSS JOIN LATERAL unnest(d.terms) word
    WHERE(d.group_id,d.ancestor_id)=(t.group_id,t.id) GROUP BY word ORDER BY count(*) DESC,word LIMIT 3) words) labels ON true
WHERE t.kind='topic' AND t.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope());

-- Historical annotation coverage remains an independent facet. Topic
-- hierarchy coverage now measures committed dialogue and its certificate.
ALTER VIEW mash_analytics_v1.coverage RENAME TO annotation_coverage;
CREATE VIEW mash_analytics_v1.coverage WITH(security_barrier=true) AS
SELECT * FROM mash_analytics_v1.annotation_coverage old
WHERE field<>'topic_hierarchy' OR NOT EXISTS(SELECT 1 FROM mash.topic_hierarchies h
    WHERE h.group_id=old.group_id AND h.kind='topic' AND h.dialogue_certificate IS NOT NULL)
UNION ALL
SELECT c.group_id,c.node_id,m.instance AS source_id,c.id AS chat_id,'topic_hierarchy'::text AS field,
       CASE WHEN h.dialogue_certificate IS NULL THEN 'missing'
            WHEN EXISTS(SELECT 1 FROM jsonb_array_elements(h.dialogue_certificate->'sources') s
                        LEFT JOIN mash.machines actual ON actual.group_id=c.group_id AND actual.node_id=s->>'node_id'
                        WHERE actual.instance IS DISTINCT FROM s->>'source_id'
                           OR actual.revision IS DISTINCT FROM (s->>'revision')::bigint)
              OR EXISTS(SELECT 1 FROM mash.turns turn
                        WHERE(turn.group_id,turn.node_id,turn.chat_id)=(c.group_id,c.node_id,c.id)
                          AND EXISTS(SELECT 1 FROM mash.messages message WHERE(message.group_id,message.node_id,message.chat_id,message.turn_id)=(turn.group_id,turn.node_id,turn.chat_id,turn.id) AND message.has_dialogue AND message.role IN('user','assistant') AND message.origin='person')
                          AND NOT EXISTS(SELECT 1 FROM mash.topic_dialogue d
                              WHERE(d.group_id,d.node_id,d.chat_id,d.turn_id,d.revision)=(turn.group_id,turn.node_id,turn.chat_id,turn.id,turn.revision))) THEN 'stale'
            ELSE 'current' END AS state,
       CASE WHEN h.dialogue_certificate IS NULL THEN 0 ELSE 2 END AS version,2 AS current_version
FROM mash.chats c JOIN mash.machines m USING(group_id,node_id)
LEFT JOIN mash.topic_hierarchies h ON(h.group_id,h.kind)=(c.group_id,'topic')
WHERE c.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND h.dialogue_certificate IS NOT NULL
  AND c.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS(SELECT 1 FROM mash.tombstones f WHERE(f.group_id,f.node_id,f.chat_id)=(c.group_id,c.node_id,c.id));
GRANT SELECT ON mash_analytics_v1.coverage TO mash_analytics_reader;

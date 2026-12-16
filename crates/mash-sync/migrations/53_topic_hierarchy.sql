-- Schema 53: a group's topics, grouped from the topic phrases annotations
-- name, in the manner of Clio: phrases embedded with the search model,
-- grouped into base topics, each named by the annotation service, and the
-- names grouped again into one or two broader levels. And its subjects: the
-- subjects of the choices annotations name ("pg", "Postgres", "PostgreSQL
-- 19"), each spelling merged with the others that name the same thing into
-- one subject with a canonical name, through the same tables (kind
-- 'subject', one level).
--
-- Like annotations they are a derived cache the service writes during a run
-- the person confirmed, never exported, and rebuilt from the phrases alone.
-- A phrase is kept with its vector (topic_phrases), so a new phrase joins
-- the nearest base topic without a request and a rebuild embeds nothing it
-- embedded before. Forgetting a chat deletes its phrases and clears the
-- name and description of every topic whose naming was shown any of them
-- (named_from); the next run names those topics again. Removing a machine
-- deletes its phrases with it. The group's hierarchy records what built it:
-- the embedding recipe, the clustering parameters, the naming prompt and
-- model; a change to any of them rebuilds it.
--
-- No stored row changes and no search view is invalidated. The analytical
-- reader is granted the six new views, which apply scope and tombstones;
-- coverage gains the topic_hierarchy and subjects fields.

CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '53' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- What built a group's topics, and how far its phrases have moved since.
CREATE TABLE mash.topic_hierarchies (
    group_id text NOT NULL,
    kind text NOT NULL CHECK (kind IN ('topic','subject')),
    version integer NOT NULL CHECK (version > 0),
    recipe text NOT NULL CHECK (char_length(recipe) BETWEEN 1 AND 200),
    parameters text NOT NULL CHECK (char_length(parameters) = 64),
    prompt_digest text NOT NULL CHECK (char_length(prompt_digest) = 64),
    model text NOT NULL CHECK (char_length(model) BETWEEN 1 AND 200),
    run_id text,
    built_at bigint NOT NULL,
    -- Phrases the last rebuild grouped.
    built_phrases bigint NOT NULL CHECK (built_phrases >= 0),
    input_tokens bigint NOT NULL DEFAULT 0 CHECK (input_tokens >= 0),
    output_tokens bigint NOT NULL DEFAULT 0 CHECK (output_tokens >= 0),
    PRIMARY KEY (group_id,kind)
);

-- One topic: level 0 is a base topic of phrases, each level above groups
-- the one below; parent_id is null at the top. A topic keeps its id across
-- rebuilds while it keeps most of its members.
CREATE TABLE mash.topics (
    group_id text NOT NULL,
    id text NOT NULL CHECK (char_length(id) = 16),
    kind text NOT NULL CHECK (kind IN ('topic','subject')),
    level smallint NOT NULL CHECK (level BETWEEN 0 AND 2),
    parent_id text CHECK (parent_id IS NULL OR char_length(parent_id) = 16),
    -- Null until named, and again once a chat its naming was shown is forgotten.
    title text CHECK (title IS NULL OR char_length(title) BETWEEN 1 AND 80),
    description text CHECK (description IS NULL OR char_length(description) BETWEEN 1 AND 300),
    -- Base topics: the mean of their phrases' vectors; above: of their
    -- children's. Unit length; what a new phrase is compared with.
    centroid real[] NOT NULL,
    -- The chats ('<node>' || chr(31) || '<chat>') whose phrases its naming
    -- was shown, its children's included.
    named_from text[] NOT NULL DEFAULT '{}',
    written_at bigint NOT NULL,
    PRIMARY KEY (group_id,id),
    CHECK ((title IS NULL) = (description IS NULL)),
    CHECK (kind = 'topic' OR (level = 0 AND parent_id IS NULL))
);
CREATE INDEX topics_parent ON mash.topics(group_id,parent_id);
CREATE INDEX topics_named_from ON mash.topics USING gin (named_from);

-- One topic phrase of a chat's latest annotation, its vector and the base
-- topic it belongs to: null until it is placed.
CREATE TABLE mash.topic_phrases (
    group_id text NOT NULL,
    node_id text NOT NULL,
    chat_id text NOT NULL,
    -- A topic phrase, or a choice's subject as the annotation spelled it.
    kind text NOT NULL CHECK (kind IN ('topic','subject')),
    phrase text NOT NULL CHECK (char_length(phrase) BETWEEN 1 AND 120),
    recipe text NOT NULL CHECK (char_length(recipe) BETWEEN 1 AND 200),
    vector real[] NOT NULL,
    topic_id text CHECK (topic_id IS NULL OR char_length(topic_id) = 16),
    -- Cosine similarity to the topic's centroid when placed.
    similarity real,
    added_at bigint NOT NULL,
    PRIMARY KEY (group_id,node_id,chat_id,kind,phrase),
    CHECK ((topic_id IS NULL) = (similarity IS NULL)),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines(group_id,node_id) ON DELETE CASCADE
);
CREATE INDEX topic_phrases_topic ON mash.topic_phrases(group_id,topic_id);
CREATE INDEX topics_kind ON mash.topics(group_id,kind);

CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.topic_hierarchies
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.topics
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.topic_phrases
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

-- One row per topic phrase of the scope's chats, with its base topic once
-- placed.
CREATE VIEW mash_analytics_v1.topic_phrases WITH (security_barrier=true) AS
SELECT p.group_id,p.node_id,m.instance AS source_id,p.chat_id,p.phrase,t.id AS topic_id,
       CASE WHEN t.id IS NULL THEN NULL ELSE p.similarity::double precision END AS similarity,
       to_timestamp(p.added_at/1000.0) AS added_at
FROM mash.topic_phrases p
JOIN mash.machines m USING (group_id,node_id)
JOIN mash.chats c ON (c.group_id,c.node_id,c.id) = (p.group_id,p.node_id,p.chat_id)
LEFT JOIN mash.topics t ON (t.group_id,t.id) = (p.group_id,p.topic_id) AND t.level = 0
WHERE p.kind = 'topic'
  AND p.group_id = (SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND p.node_id = ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones f
                  WHERE (f.group_id,f.node_id,f.chat_id) = (p.group_id,p.node_id,p.chat_id));

GRANT SELECT ON mash_analytics_v1.topic_phrases TO mash_analytics_reader;

-- One row per chat and topic it falls under, at every level: its base
-- topics and each one's ancestors, with how many of its phrases are there.
CREATE VIEW mash_analytics_v1.chat_topics WITH (security_barrier=true) AS
SELECT p.group_id,p.node_id,p.source_id,p.chat_id,t.level::bigint AS level,t.id AS topic_id,
       t.title,t.parent_id,(t.parent_id IS NULL) AS top,count(*) AS phrases
FROM mash_analytics_v1.topic_phrases p
JOIN mash.topics t0 ON (t0.group_id,t0.id) = (p.group_id,p.topic_id)
LEFT JOIN mash.topics t1 ON (t1.group_id,t1.id) = (t0.group_id,t0.parent_id)
LEFT JOIN mash.topics t2 ON (t2.group_id,t2.id) = (t1.group_id,t1.parent_id)
CROSS JOIN LATERAL (VALUES (t0.id),(t1.id),(t2.id)) l(id)
JOIN mash.topics t ON (t.group_id,t.id) = (p.group_id,l.id)
GROUP BY p.group_id,p.node_id,p.source_id,p.chat_id,t.level,t.id,t.title,t.parent_id;

GRANT SELECT ON mash_analytics_v1.chat_topics TO mash_analytics_reader;

-- One row per topic with a chat in scope: its level and parent, its name,
-- and the chats and phrases under it.
CREATE VIEW mash_analytics_v1.topics WITH (security_barrier=true) AS
SELECT t.group_id,t.id AS topic_id,t.level::bigint AS level,t.parent_id,t.title,t.description,
       (t.parent_id IS NULL) AS top,s.chats,s.phrases,to_timestamp(t.written_at/1000.0) AS written_at
FROM mash.topics t
JOIN LATERAL (SELECT count(*) AS chats,coalesce(sum(x.phrases),0)::bigint AS phrases
              FROM mash_analytics_v1.chat_topics x
              WHERE (x.group_id,x.topic_id) = (t.group_id,t.id)) s ON s.chats > 0
WHERE t.kind = 'topic' AND t.group_id = (SELECT group_id FROM mash_analytics_v1.authorized_scope());

GRANT SELECT ON mash_analytics_v1.topics TO mash_analytics_reader;

-- One row per mention of a choice's subject in the scope's chats, as the
-- annotation spelled it (variant), with the subject it was merged into
-- once placed.
CREATE VIEW mash_analytics_v1.subject_mentions WITH (security_barrier=true) AS
SELECT p.group_id,p.node_id,m.instance AS source_id,p.chat_id,p.phrase AS variant,
       t.id AS subject_id,t.title AS subject,
       CASE WHEN t.id IS NULL THEN NULL ELSE p.similarity::double precision END AS similarity,
       to_timestamp(p.added_at/1000.0) AS added_at
FROM mash.topic_phrases p
JOIN mash.machines m USING (group_id,node_id)
JOIN mash.chats c ON (c.group_id,c.node_id,c.id) = (p.group_id,p.node_id,p.chat_id)
LEFT JOIN mash.topics t ON (t.group_id,t.id) = (p.group_id,p.topic_id) AND t.kind = 'subject'
WHERE p.kind = 'subject'
  AND p.group_id = (SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND p.node_id = ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones f
                  WHERE (f.group_id,f.node_id,f.chat_id) = (p.group_id,p.node_id,p.chat_id));

GRANT SELECT ON mash_analytics_v1.subject_mentions TO mash_analytics_reader;

-- One row per chat and subject its choices name, with the spellings used.
CREATE VIEW mash_analytics_v1.chat_subjects WITH (security_barrier=true) AS
SELECT group_id,node_id,source_id,chat_id,subject_id,subject,
       string_agg(DISTINCT variant,' | ' ORDER BY variant) AS variants,count(*) AS mentions
FROM mash_analytics_v1.subject_mentions
WHERE subject_id IS NOT NULL
GROUP BY group_id,node_id,source_id,chat_id,subject_id,subject;

GRANT SELECT ON mash_analytics_v1.chat_subjects TO mash_analytics_reader;

-- One row per subject with a chat in scope: its canonical name, how it was
-- spelled, and the chats and mentions naming it.
CREATE VIEW mash_analytics_v1.subjects WITH (security_barrier=true) AS
SELECT t.group_id,t.id AS subject_id,t.title AS subject,t.description,s.chats,s.mentions,
       s.variants,to_timestamp(t.written_at/1000.0) AS written_at
FROM mash.topics t
JOIN LATERAL (SELECT count(DISTINCT (x.node_id,x.chat_id)) AS chats,count(*) AS mentions,
                     string_agg(DISTINCT x.variant,' | ' ORDER BY x.variant) AS variants
              FROM mash_analytics_v1.subject_mentions x
              WHERE (x.group_id,x.subject_id) = (t.group_id,t.id)) s ON s.chats > 0
WHERE t.kind = 'subject' AND t.group_id = (SELECT group_id FROM mash_analytics_v1.authorized_scope());

GRANT SELECT ON mash_analytics_v1.subjects TO mash_analytics_reader;

-- As schema 52, with topic_hierarchy: missing when the chat's latest
-- annotation names no topics, current when every phrase it names is placed
-- in a topic, stale while some are not yet; and subjects, the same for the
-- subjects of its choices. Like the other annotation fields, either reads
-- excluded while missing or stale for a chat the person left out.
CREATE OR REPLACE VIEW mash_analytics_v1.coverage WITH (security_barrier=true) AS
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
                  WHERE (forgotten.group_id,forgotten.node_id,forgotten.chat_id)=(c.group_id,c.node_id,c.id))
UNION ALL
SELECT c.group_id,c.node_id,machine.instance AS source_id,c.id AS chat_id,f.field,
       CASE WHEN f.state IN ('missing','stale') AND ex.excluded THEN 'excluded' ELSE f.state END AS state,
       f.version,f.current_version
FROM mash.chats c
JOIN mash.machines machine USING(group_id,node_id)
CROSS JOIN LATERAL (SELECT mash.annotation_excluded(c.group_id,c.node_id,c.id,c.provider,c.repository,
                                                    c.main_project,c.project) AS excluded) ex
LEFT JOIN LATERAL (SELECT x.group_id,x.node_id,x.chat_id,x.input_digest,x.status,x.annotator_version,
                          x.annotator,x.model,x.source,
                          EXISTS (SELECT 1 FROM mash.chat_annotation_facts t
                                  WHERE (t.group_id,t.node_id,t.chat_id,t.annotator,t.annotator_version,
                                         t.model,t.input_digest,t.source)
                                      = (x.group_id,x.node_id,x.chat_id,x.annotator,x.annotator_version,
                                         x.model,x.input_digest,x.source)
                                    AND t.facet='topic') AS topics
                   FROM mash.chat_annotations x
                   WHERE (x.group_id,x.node_id,x.chat_id)=(c.group_id,c.node_id,c.id)
                     AND x.annotator='chat_facets'
                   ORDER BY (x.source='person' AND x.input_digest IS NOT DISTINCT FROM c.fingerprint) DESC,
                            x.written_at DESC,x.annotator_version DESC,x.model,x.input_digest,x.source DESC
                   LIMIT 1) a ON true
LEFT JOIN LATERAL (SELECT bool_or(n.status='failed') AS failed,max(n.last_ordinal) AS reached,
                          max(n.annotator_version) AS version
                   FROM mash.chapter_notes n
                   WHERE (n.group_id,n.node_id,n.chat_id)=(c.group_id,c.node_id,c.id)) n ON true
LEFT JOIN LATERAL (SELECT count(*) AS wanted,
                          count(*) FILTER (WHERE EXISTS (
                              SELECT 1 FROM mash.topic_phrases p
                              JOIN mash.topics topic ON (topic.group_id,topic.id)=(p.group_id,p.topic_id)
                              WHERE (p.group_id,p.node_id,p.chat_id,p.kind,p.phrase)
                                  = (t.group_id,t.node_id,t.chat_id,'topic',t.subject))) AS placed
                   FROM mash.chat_annotation_facts t
                   WHERE a.status='ok'
                     AND (t.group_id,t.node_id,t.chat_id,t.annotator,t.annotator_version,t.model,
                          t.input_digest,t.source)
                       = (a.group_id,a.node_id,a.chat_id,a.annotator,a.annotator_version,a.model,
                          a.input_digest,a.source)
                     AND t.facet='topic') h ON true
LEFT JOIN LATERAL (SELECT count(*) AS wanted,
                          count(*) FILTER (WHERE EXISTS (
                              SELECT 1 FROM mash.topic_phrases p
                              JOIN mash.topics subject ON (subject.group_id,subject.id)=(p.group_id,p.topic_id)
                              WHERE (p.group_id,p.node_id,p.chat_id,p.kind,p.phrase)
                                  = (t.group_id,t.node_id,t.chat_id,'subject',t.subject))) AS placed
                   FROM mash.chat_annotation_facts t
                   WHERE a.status='ok'
                     AND (t.group_id,t.node_id,t.chat_id,t.annotator,t.annotator_version,t.model,
                          t.input_digest,t.source)
                       = (a.group_id,a.node_id,a.chat_id,a.annotator,a.annotator_version,a.model,
                          a.input_digest,a.source)
                     AND t.facet='choice') j ON true
CROSS JOIN LATERAL (VALUES
    ('annotations',
     CASE WHEN a.status IS NULL THEN 'missing'
          WHEN a.input_digest IS DISTINCT FROM c.fingerprint THEN 'stale'
          WHEN a.status<>'ok' THEN a.status
          WHEN a.annotator_version<2 THEN 'stale'
          ELSE 'current' END,
     coalesce(a.annotator_version,0),2),
    ('chapter_notes',
     CASE WHEN n.version IS NULL THEN 'missing'
          WHEN n.failed THEN 'failed'
          WHEN n.reached < (SELECT max(m.ordinal) FROM mash.messages m
                            WHERE (m.group_id,m.node_id,m.chat_id)=(c.group_id,c.node_id,c.id)) THEN 'stale'
          ELSE 'current' END,
     coalesce(n.version,0),2),
    ('topics',
     CASE WHEN NOT coalesce(a.topics,false) THEN 'missing'
          WHEN a.input_digest IS DISTINCT FROM c.fingerprint THEN 'stale'
          ELSE 'current' END,
     CASE WHEN coalesce(a.topics,false) THEN a.annotator_version ELSE 0 END,2),
    ('topic_hierarchy',
     CASE WHEN coalesce(h.wanted,0)=0 THEN 'missing'
          WHEN h.placed<h.wanted THEN 'stale'
          ELSE 'current' END,
     CASE WHEN coalesce(h.placed,0)>0 THEN 1 ELSE 0 END,1),
    ('subjects',
     CASE WHEN coalesce(j.wanted,0)=0 THEN 'missing'
          WHEN j.placed<j.wanted THEN 'stale'
          ELSE 'current' END,
     CASE WHEN coalesce(j.placed,0)>0 THEN 1 ELSE 0 END,1)
) f(field,state,version,current_version)
WHERE c.group_id=(SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND c.node_id=ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones forgotten
                  WHERE (forgotten.group_id,forgotten.node_id,forgotten.chat_id)=(c.group_id,c.node_id,c.id));

-- Why a run did not bring its group's topics up to date, if it did not.
ALTER TABLE mash.annotation_runs
    ADD COLUMN topics_message text CHECK (topics_message IS NULL OR char_length(topics_message) BETWEEN 1 AND 1000);

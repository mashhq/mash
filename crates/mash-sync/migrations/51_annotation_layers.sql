-- Schema 45: annotations in two layers, and the person's corrections.
--
-- Each chapter of a chat gets a note (chapter_notes): a few summary
-- sentences, its friction moments and the person's choices, each citing a
-- message, written once by the annotator for the chapter's boundaries; a
-- closed chapter keeps its note, and only a growing chat's last chapter is
-- written again. The chat's annotation is then written over those notes:
-- its goal, outcome and topic phrases cite chapter sentences (sources) and
-- through them messages; its friction and choices are chapter items. Like
-- the annotations, notes are a derived cache: never exported, deleted with a
-- forgotten chat, and gone with the machine.
--
-- A correction is the
-- annotation as the person left it (an outcome or goal category changed, a
-- friction moment or choice removed, or the whole of it marked wrong),
-- written beside the model's with source 'person' for the same chat
-- content. Who wrote a row is part of its key, so the model writing that
-- content again never replaces the person's, and the person's reads as the
-- chat's latest until the chat changes. Each correction keeps a receipt, so
-- a request repeated with its operation ID is answered without writing
-- twice; receipts go with their chat when it is forgotten. It upgrades the
-- previous schema in place and in one transaction.
--
-- No stored row changes and no search view is invalidated. The two views
-- keep their columns; annotation_facts gains source and sources at its end,
-- and its facets topic.

CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '51' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

ALTER TABLE mash.chat_annotation_facts
    ADD COLUMN source text NOT NULL DEFAULT 'model' CHECK (source IN ('model','agent','person'));

DO $$
DECLARE
    reference text;
BEGIN
    SELECT conname INTO STRICT reference FROM pg_catalog.pg_constraint
     WHERE conrelid = 'mash.chat_annotation_facts'::regclass AND contype = 'f';
    EXECUTE format('ALTER TABLE mash.chat_annotation_facts DROP CONSTRAINT %I', reference);
END
$$;
ALTER TABLE mash.chat_annotation_facts DROP CONSTRAINT chat_annotation_facts_pkey;
ALTER TABLE mash.chat_annotations DROP CONSTRAINT chat_annotations_pkey;
ALTER TABLE mash.chat_annotations ADD CONSTRAINT chat_annotations_pkey
    PRIMARY KEY (group_id,node_id,chat_id,annotator,annotator_version,model,input_digest,source);
ALTER TABLE mash.chat_annotation_facts ADD CONSTRAINT chat_annotation_facts_pkey
    PRIMARY KEY (group_id,node_id,chat_id,annotator,annotator_version,model,input_digest,source,ordinal);
ALTER TABLE mash.chat_annotation_facts ADD CONSTRAINT chat_annotation_facts_annotation_fkey
    FOREIGN KEY (group_id,node_id,chat_id,annotator,annotator_version,model,input_digest,source)
    REFERENCES mash.chat_annotations(group_id,node_id,chat_id,annotator,annotator_version,model,input_digest,source)
    ON DELETE CASCADE;

-- A claim of the chat's annotation names the chapter items it rests on:
-- `<chapter's first message>#<item>`. Topic phrases are a facet of their own.
ALTER TABLE mash.chat_annotation_facts ADD COLUMN sources text[] NOT NULL DEFAULT '{}';
DO $$
DECLARE
    name text;
BEGIN
    FOR name IN SELECT conname FROM pg_catalog.pg_constraint
                 WHERE conrelid = 'mash.chat_annotation_facts'::regclass AND contype = 'c'
                   AND pg_catalog.pg_get_constraintdef(oid) LIKE '%facet%'
    LOOP
        EXECUTE format('ALTER TABLE mash.chat_annotation_facts DROP CONSTRAINT %I', name);
    END LOOP;
END
$$;
ALTER TABLE mash.chat_annotation_facts ADD CONSTRAINT chat_annotation_facts_claim CHECK (CASE facet
    WHEN 'goal' THEN value IN ('build_feature','fix_bug','refactor','investigate','review','test',
                               'document','deploy_release','configure_tooling','research',
                               'plan_design','analyze_data','other') AND subject IS NULL
    WHEN 'outcome' THEN value IN ('done','partly','abandoned','blocked','unclear') AND subject IS NULL
    WHEN 'friction' THEN value IS NULL AND subject IS NULL
    WHEN 'choice' THEN value IN ('design','technology','process') AND subject IS NOT NULL
    WHEN 'topic' THEN value IS NULL AND subject IS NOT NULL
    ELSE false END);

-- One chapter's note: the chapter by its first message and its boundaries
-- when read, who wrote it, and whether it passed.
CREATE TABLE mash.chapter_notes (
    group_id text NOT NULL,
    node_id text NOT NULL,
    chat_id text NOT NULL,
    message_id text NOT NULL,
    last_ordinal bigint NOT NULL,
    messages bigint NOT NULL CHECK (messages > 0),
    annotator_version integer NOT NULL CHECK (annotator_version > 0),
    model text NOT NULL CHECK (char_length(model) BETWEEN 1 AND 200),
    prompt_digest text NOT NULL CHECK (char_length(prompt_digest) = 64),
    status text NOT NULL CHECK (status IN ('ok','failed')),
    reason text CHECK (reason IS NULL OR char_length(reason) BETWEEN 1 AND 1000),
    run_id text,
    input_tokens bigint CHECK (input_tokens >= 0),
    output_tokens bigint CHECK (output_tokens >= 0),
    written_at bigint NOT NULL,
    PRIMARY KEY (group_id,node_id,chat_id,message_id,annotator_version,model),
    CHECK ((status = 'ok') = (reason IS NULL)),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines(group_id,node_id) ON DELETE CASCADE
);

-- Its items, in order: summary sentences, friction moments and choices,
-- each citing a message with the words of it that show the item.
CREATE TABLE mash.chapter_note_items (
    group_id text NOT NULL,
    node_id text NOT NULL,
    chat_id text NOT NULL,
    message_id text NOT NULL,
    annotator_version integer NOT NULL,
    model text NOT NULL,
    ordinal integer NOT NULL CHECK (ordinal BETWEEN 0 AND 31),
    kind text NOT NULL CHECK (kind IN ('sentence','friction','choice')),
    value text,
    subject text CHECK (subject IS NULL OR char_length(subject) BETWEEN 1 AND 100),
    statement text NOT NULL CHECK (char_length(statement) BETWEEN 1 AND 500),
    cited text NOT NULL,
    -- Who wrote the cited message: the person, a prompt or the agent.
    cited_by text NOT NULL CHECK (cited_by IN ('person','prompt','agent')),
    quote text NOT NULL CHECK (char_length(quote) BETWEEN 1 AND 200),
    PRIMARY KEY (group_id,node_id,chat_id,message_id,annotator_version,model,ordinal),
    CHECK ((kind = 'choice') = (value IS NOT NULL AND subject IS NOT NULL)),
    CHECK (kind <> 'choice' OR value IN ('design','technology','process')),
    FOREIGN KEY (group_id,node_id,chat_id,message_id,annotator_version,model)
        REFERENCES mash.chapter_notes(group_id,node_id,chat_id,message_id,annotator_version,model)
        ON DELETE CASCADE
);
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.chapter_notes
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.chapter_note_items
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

-- A chat's summary written over its chapter notes, sentence by sentence,
-- each with the note items it rests on ('<chapter>#<ordinal>'). It goes with
-- its summary: replaced or forgotten with it.
CREATE TABLE mash.chapter_summary_sentences (
    group_id text NOT NULL,
    node_id text NOT NULL,
    chat_id text NOT NULL,
    ordinal integer NOT NULL CHECK (ordinal BETWEEN 0 AND 7),
    statement text NOT NULL CHECK (char_length(statement) BETWEEN 1 AND 500),
    sources text[] NOT NULL CHECK (cardinality(sources) BETWEEN 1 AND 6),
    PRIMARY KEY (group_id,node_id,chat_id,ordinal),
    FOREIGN KEY (group_id,node_id,chat_id)
        REFERENCES mash.chapter_summaries(group_id,node_id,chat_id) ON DELETE CASCADE
);
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.chapter_summary_sentences
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

-- What a run planned and did of chapter notes.
ALTER TABLE mash.annotation_runs
    ADD COLUMN chapters_planned bigint NOT NULL DEFAULT 0 CHECK (chapters_planned >= 0),
    ADD COLUMN chapters_done bigint NOT NULL DEFAULT 0 CHECK (chapters_done >= 0);

-- One receipt per correction, by the machine that holds the chat.
CREATE TABLE mash.annotation_operations (
    group_id text NOT NULL,
    node_id text NOT NULL,
    operation_id text NOT NULL CHECK (char_length(operation_id) BETWEEN 1 AND 256),
    chat_id text NOT NULL,
    request_digest text NOT NULL CHECK (char_length(request_digest) = 64),
    -- The revision of the annotation the correction wrote.
    revision text NOT NULL CHECK (char_length(revision) = 64),
    committed_at bigint NOT NULL,
    PRIMARY KEY (group_id,node_id,operation_id),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines(group_id,node_id) ON DELETE CASCADE
);
CREATE INDEX annotation_operations_chat ON mash.annotation_operations(group_id,node_id,chat_id);
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.annotation_operations
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

-- As schema 44, but the person's correction for the chat's current content
-- is its latest whenever it was written, and each row's facts are its own.
CREATE OR REPLACE VIEW mash_analytics_v1.annotations WITH (security_barrier=true) AS
SELECT a.group_id,a.node_id,m.instance AS source_id,a.chat_id,a.annotator,a.annotator_version,
       a.model,a.input_digest,
       CASE WHEN a.input_digest IS DISTINCT FROM c.fingerprint THEN 'stale'
            WHEN a.status = 'ok' THEN 'current'
            ELSE a.status END AS state,
       row_number() OVER (PARTITION BY a.group_id,a.node_id,a.chat_id,a.annotator
                          ORDER BY (a.source = 'person' AND a.input_digest IS NOT DISTINCT FROM c.fingerprint) DESC,
                                   a.written_at DESC,a.annotator_version DESC,a.model,a.input_digest,
                                   a.source DESC) = 1
           AS latest,
       a.source,a.reason,a.run_id,to_timestamp(a.written_at/1000.0) AS written_at,
       (SELECT f.value FROM mash.chat_annotation_facts f
         WHERE (f.group_id,f.node_id,f.chat_id,f.annotator,f.annotator_version,f.model,f.input_digest,f.source)
             = (a.group_id,a.node_id,a.chat_id,a.annotator,a.annotator_version,a.model,a.input_digest,a.source)
           AND f.facet = 'goal' ORDER BY f.ordinal LIMIT 1) AS goal,
       (SELECT f.value FROM mash.chat_annotation_facts f
         WHERE (f.group_id,f.node_id,f.chat_id,f.annotator,f.annotator_version,f.model,f.input_digest,f.source)
             = (a.group_id,a.node_id,a.chat_id,a.annotator,a.annotator_version,a.model,a.input_digest,a.source)
           AND f.facet = 'outcome' ORDER BY f.ordinal LIMIT 1) AS outcome,
       (SELECT count(*) FROM mash.chat_annotation_facts f
         WHERE (f.group_id,f.node_id,f.chat_id,f.annotator,f.annotator_version,f.model,f.input_digest,f.source)
             = (a.group_id,a.node_id,a.chat_id,a.annotator,a.annotator_version,a.model,a.input_digest,a.source)
           AND f.facet = 'friction') AS friction_count,
       (SELECT count(*) FROM mash.chat_annotation_facts f
         WHERE (f.group_id,f.node_id,f.chat_id,f.annotator,f.annotator_version,f.model,f.input_digest,f.source)
             = (a.group_id,a.node_id,a.chat_id,a.annotator,a.annotator_version,a.model,a.input_digest,a.source)
           AND f.facet = 'choice') AS choice_count,
       a.input_tokens,a.output_tokens
FROM mash.chat_annotations a
JOIN mash.machines m USING (group_id,node_id)
JOIN mash.chats c ON (c.group_id,c.node_id,c.id) = (a.group_id,a.node_id,a.chat_id)
WHERE a.group_id = (SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND a.node_id = ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                  WHERE (t.group_id,t.node_id,t.chat_id) = (a.group_id,a.node_id,a.chat_id));

CREATE OR REPLACE VIEW mash_analytics_v1.annotation_facts WITH (security_barrier=true) AS
SELECT f.group_id,f.node_id,a.source_id,f.chat_id,f.annotator,f.annotator_version,f.model,
       a.state,a.latest,a.written_at,f.ordinal,f.facet,f.value,f.subject,f.statement,f.message_id,
       f.quote,f.source,array_to_string(f.sources,' ') AS sources
FROM mash.chat_annotation_facts f
JOIN mash_analytics_v1.annotations a
  ON (a.group_id,a.node_id,a.chat_id,a.annotator,a.annotator_version,a.model,a.input_digest,a.source)
   = (f.group_id,f.node_id,f.chat_id,f.annotator,f.annotator_version,f.model,f.input_digest,f.source);

-- As schema 44, with what each run planned and did of chapter notes.
CREATE OR REPLACE VIEW mash_analytics_v1.annotation_runs WITH (security_barrier=true) AS
SELECT r.group_id,r.node_id,m.instance AS source_id,r.id,r.annotator,r.annotator_version,
       r.model,r.service,r.requested_by,r.state,
       to_timestamp(r.started_at/1000.0) AS started_at,
       to_timestamp(r.finished_at/1000.0) AS finished_at,
       r.chats_planned,r.chats_done,r.chats_failed,r.chats_excluded,
       r.estimated_input_tokens,r.estimated_output_tokens,r.estimated_cost_usd,
       r.input_tokens,r.output_tokens,r.cost_usd,r.chapters_planned,r.chapters_done
FROM mash.annotation_runs r
JOIN mash.machines m USING (group_id,node_id)
WHERE r.group_id = (SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND r.node_id = ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[]);

-- One row per item of a chapter's note, by the chapter's first message and
-- the boundaries it was written for: how a claim's sources resolve (item is
-- '<chapter>#<ordinal>'), and what each item cites.
CREATE VIEW mash_analytics_v1.chapter_notes WITH (security_barrier=true) AS
SELECT n.group_id,n.node_id,m.instance AS source_id,n.chat_id,n.message_id AS chapter,
       n.last_ordinal,n.messages,n.annotator_version,n.model,n.status,n.reason,
       to_timestamp(n.written_at/1000.0) AS written_at,
       i.ordinal,n.message_id || '#' || i.ordinal AS item,i.kind,i.value,i.subject,i.statement,
       i.cited AS message_id,i.cited_by,i.quote
FROM mash.chapter_notes n
JOIN mash.machines m USING (group_id,node_id)
JOIN mash.chats c ON (c.group_id,c.node_id,c.id) = (n.group_id,n.node_id,n.chat_id)
LEFT JOIN mash.chapter_note_items i
  ON (i.group_id,i.node_id,i.chat_id,i.message_id,i.annotator_version,i.model)
   = (n.group_id,n.node_id,n.chat_id,n.message_id,n.annotator_version,n.model)
WHERE n.group_id = (SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND n.node_id = ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                  WHERE (t.group_id,t.node_id,t.chat_id) = (n.group_id,n.node_id,n.chat_id));

GRANT SELECT ON mash_analytics_v1.chapter_notes TO mash_analytics_reader;

-- One row per sentence of a chat's summary written over its chapter notes,
-- with the note items it rests on (as chapter_notes.item, space separated).
CREATE VIEW mash_analytics_v1.chat_summaries WITH (security_barrier=true) AS
SELECT s.group_id,s.node_id,m.instance AS source_id,s.chat_id,
       c.written_at,s.ordinal,s.statement,array_to_string(s.sources,' ') AS sources
FROM mash.chapter_summary_sentences s
JOIN mash.chapter_summaries c USING (group_id,node_id,chat_id)
JOIN mash.machines m USING (group_id,node_id)
JOIN mash.chats ch ON (ch.group_id,ch.node_id,ch.id) = (s.group_id,s.node_id,s.chat_id)
WHERE s.group_id = (SELECT group_id FROM mash_analytics_v1.authorized_scope())
  AND s.node_id = ANY((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[])
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                  WHERE (t.group_id,t.node_id,t.chat_id) = (s.group_id,s.node_id,s.chat_id));

GRANT SELECT ON mash_analytics_v1.chat_summaries TO mash_analytics_reader;

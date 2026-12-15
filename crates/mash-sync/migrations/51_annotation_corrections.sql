-- Schema 45: the person's corrections of annotations. A correction is the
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
-- keep their columns; annotation_facts gains source at its end.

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
       f.quote,f.source
FROM mash.chat_annotation_facts f
JOIN mash_analytics_v1.annotations a
  ON (a.group_id,a.node_id,a.chat_id,a.annotator,a.annotator_version,a.model,a.input_digest,a.source)
   = (f.group_id,f.node_id,f.chat_id,f.annotator,f.annotator_version,f.model,f.input_digest,f.source);

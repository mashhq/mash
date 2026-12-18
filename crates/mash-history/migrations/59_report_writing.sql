-- Durable admission and receipts for service-owned report writing. A
-- receipt stores a scope digest and execution state. Saved report content
-- stays in its existing store. Search views and reader privileges are unchanged.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '59' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

CREATE TABLE mash.report_writing (
    group_id text NOT NULL,
    attempt text NOT NULL CHECK (attempt ~ '^[0-9a-f]{32}$'),
    owner text NOT NULL,
    parent text,
    scope_key text NOT NULL CHECK (scope_key ~ '^[0-9a-f]{64}$'),
    section text NOT NULL,
    receipt_order bigint GENERATED ALWAYS AS IDENTITY,
    instance text CHECK (instance ~ '^[0-9a-f]{32}$'),
    state text CHECK (state IN ('writing','complete','failed')),
    started_at text,
    finished_at text,
    reason text CHECK (char_length(reason) <= 2048),
    PRIMARY KEY (group_id,attempt),
    FOREIGN KEY (group_id,owner) REFERENCES mash.report_writing(group_id,attempt) ON DELETE CASCADE,
    FOREIGN KEY (group_id,parent) REFERENCES mash.report_writing(group_id,attempt),
    CHECK (parent IS NULL OR (attempt=owner AND section<>'automatic_month')),
    CHECK ((attempt=owner)=(instance IS NOT NULL)),
    CHECK ((attempt=owner)=(state IS NOT NULL)),
    CHECK ((attempt=owner)=(started_at IS NOT NULL)),
    CHECK (coalesce(state IN ('complete','failed'),false)=(finished_at IS NOT NULL)),
    CHECK (coalesce(state='failed',false)=(reason IS NOT NULL))
);
CREATE INDEX report_writing_latest ON mash.report_writing(group_id,scope_key,section,receipt_order DESC);
CREATE INDEX report_writing_active ON mash.report_writing(group_id,instance) WHERE state='writing' AND parent IS NULL;
CREATE INDEX report_writing_children ON mash.report_writing(group_id,parent) WHERE state='writing' AND parent IS NOT NULL;
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.report_writing
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

-- Schema 29: a full-text key on every memory record revision, so records are
-- ranked by PostgreSQL's built-in text search. It upgrades schema 28 in place
-- and in one transaction; SQLx refuses a ledger that records a schema this
-- build does not contain, before applying anything.
--
-- The key is built only from the masked display text the analytical views
-- already show: the statement (weight A), the rationale (B) and the cited
-- quotes (C). A credential masked there is not in the key. It uses the
-- `simple` configuration, which neither stems nor guesses a language, after
-- ASCII punctuation becomes spaces so paths and identifiers split into their
-- words. The writers keep it current from here on; this fills the rows that
-- exist. Records number hundreds to a few thousand, so the fill is one
-- statement here, not a background task.

-- Fence the previous release's writers first: after this commits, none of
-- them can add a revision without its key.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog'
    AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '29' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

-- Nullable without a default: no table rewrite before the fill.
ALTER TABLE mash.record_revisions ADD COLUMN search_text tsvector;

UPDATE mash.record_revisions v SET search_text =
    setweight(to_tsvector('pg_catalog.simple'::regconfig, translate(coalesce(v.display_body ->> 'statement', ''), '!"#$%&''()*+,-./:;<=>?@[\]^_`{|}~', repeat(' ', 32))), 'A')
    || setweight(to_tsvector('pg_catalog.simple'::regconfig, translate(coalesce(v.display_body ->> 'rationale', ''), '!"#$%&''()*+,-./:;<=>?@[\]^_`{|}~', repeat(' ', 32))), 'B')
    || setweight(to_tsvector('pg_catalog.simple'::regconfig, translate(left(coalesce((
            SELECT string_agg(e.display_quote, ' ' ORDER BY e."position")
            FROM mash.record_evidence e
            WHERE e.group_id = v.group_id AND e.node_id = v.node_id
              AND e.record_id = v.record_id AND e.revision = v.revision), ''), 100000), '!"#$%&''()*+,-./:;<=>?@[\]^_`{|}~', repeat(' ', 32))), 'C');

CREATE INDEX record_revisions_search ON mash.record_revisions USING gin (search_text);

-- Schema 47: a machine's record revision moves from its machine row to a row
-- of its own, mash.record_state, which every writer of the machine's records
-- locks. Ingestion holds the machine row for as long as it commits a source,
-- minutes for a very large one; a memory save, review or move waited for it
-- and failed at the 30-second lock limit, although it changes nothing
-- ingestion reads or writes. Writers that do conflict take both locks, the
-- machine row first: a chat's forget, which purges the records citing the
-- chat, an extraction, which checks the chat's ingested version, an import
-- and a retirement. Every machine has its row from the moment it is admitted
-- (a trigger adds it) and loses it with the machine.
--
-- The analytical sources view keeps its record_revision column, now read
-- from the new row. No history changes and no search view is invalidated.
-- It upgrades the previous schema in place and in one transaction.

CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '47' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

CREATE TABLE mash.record_state (
    group_id text NOT NULL,
    node_id text NOT NULL,
    revision bigint DEFAULT 0 NOT NULL CHECK (revision >= 0),
    PRIMARY KEY (group_id,node_id),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines(group_id,node_id) ON DELETE CASCADE
);
-- Filled before its writer guard, which a later build's migration
-- connection would not pass.
INSERT INTO mash.record_state(group_id,node_id,revision)
SELECT group_id,node_id,record_revision FROM mash.machines;
CREATE TRIGGER require_current_writer BEFORE INSERT OR DELETE OR UPDATE ON mash.record_state
    FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

CREATE FUNCTION mash.add_record_state() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    INSERT INTO mash.record_state(group_id,node_id) VALUES(NEW.group_id,NEW.node_id);
    RETURN NULL;
END
$$;
CREATE TRIGGER add_record_state AFTER INSERT ON mash.machines
    FOR EACH ROW EXECUTE FUNCTION mash.add_record_state();

CREATE OR REPLACE VIEW mash_analytics_v1.sources WITH (security_barrier='true') AS
 SELECT m.group_id,
    m.node_id,
    m.instance,
    m.revision,
    r.revision AS record_revision,
    m.head
   FROM ((mash.machines m
     JOIN mash.record_state r ON ((r.group_id = m.group_id) AND (r.node_id = m.node_id)))
     CROSS JOIN mash_analytics_v1.authorized_scope() s(group_id, nodes))
  WHERE ((m.group_id = s.group_id) AND (m.node_id = ANY (s.nodes)));

ALTER TABLE mash.machines DROP COLUMN record_revision;

-- Service reads and final client observations share the usage table. A client
-- event has a stable ID; service events can share a call ID without collapsing
-- distinct reads. Existing analytical and memory-read counts remain unchanged.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql SET search_path TO 'pg_catalog' AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '58' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

ALTER TABLE mash.usage_events ADD COLUMN client_event_id text;
ALTER TABLE mash.usage_events DROP CONSTRAINT usage_events_outcome_check;
ALTER TABLE mash.usage_events ADD CONSTRAINT usage_events_outcome_check CHECK (
    outcome IN ('ok','error') OR (client_event_id IS NOT NULL AND outcome = 'incomplete')
);
ALTER TABLE mash.usage_events ADD CONSTRAINT usage_client_projection CHECK (
    client_event_id IS NULL OR (
        client_event_id ~ '^[0-9a-f]{32}$'
        AND call_id IS NOT NULL AND call_id = client_event_id
        AND query IS NULL AND caller IS NULL AND client IS NULL
        AND client_version IS NULL AND mash_version IS NULL
        AND operation LIKE 'client.%'
    )
);
CREATE UNIQUE INDEX usage_client_event_identity
    ON mash.usage_events(group_id,node_id,client_event_id)
    WHERE client_event_id IS NOT NULL;
CREATE INDEX usage_observations_by_call
    ON mash.usage_events(group_id,node_id,call_id)
    WHERE call_id IS NOT NULL;

-- This generation changes inside the same group lock and transaction as
-- clear or forget. An offline client cannot upload against an older one.
CREATE TABLE mash.usage_fences (
    group_id text PRIMARY KEY,
    generation bigint NOT NULL CHECK (generation > 0),
    erased_at_ms bigint NOT NULL
);
CREATE TRIGGER current_writer BEFORE INSERT OR DELETE OR UPDATE OR TRUNCATE
    ON mash.usage_fences FOR EACH STATEMENT
    EXECUTE FUNCTION mash.require_current_writer();

CREATE OR REPLACE VIEW mash_analytics_v1.usage WITH (security_barrier='true') AS
SELECT u.group_id,u.node_id,m.instance AS source_id,u.id,
    to_timestamp(u.occurred_at::double precision / 1000::double precision) AS occurred_at,
    u.operation,u.caller,u.client,u.client_version,u.mash_version,u.caller_session,
    u.query,u.parameters::text AS parameters,u.outcome,u.error_kind,u.result_count,
    u.latency_ms,u.call_id
FROM mash.usage_events u JOIN mash.machines m USING (group_id,node_id)
WHERE u.client_event_id IS NULL
    AND u.group_id = (SELECT group_id FROM mash_analytics_v1.authorized_scope())
    AND u.node_id = ANY ((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[]);

CREATE VIEW mash_analytics_v1.usage_client WITH (security_barrier='true') AS
SELECT u.group_id,u.node_id,m.instance AS source_id,u.client_event_id AS call_id,
    to_timestamp(u.occurred_at::double precision / 1000::double precision) AS occurred_at,
    substr(u.operation,8) AS operation,u.parameters::text AS diagnostics,
    u.outcome,u.error_kind,u.result_count,u.latency_ms
FROM mash.usage_events u JOIN mash.machines m USING (group_id,node_id)
WHERE u.client_event_id IS NOT NULL
    AND u.group_id = (SELECT group_id FROM mash_analytics_v1.authorized_scope())
    AND u.node_id = ANY ((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[]);
GRANT SELECT ON mash_analytics_v1.usage_client TO mash_analytics_reader;

CREATE VIEW mash_analytics_v1.usage_client_results WITH (security_barrier='true') AS
SELECT u.source_id AS usage_source_id,u.call_id,(r.position-1) AS position,
    holder.instance AS source_id,holder.node_id AS node,
    r.value->>'chat' AS chat_id,r.value->>'record' AS record_id
FROM mash_analytics_v1.usage_client u
JOIN mash.usage_events e ON (e.group_id,e.node_id,e.client_event_id)=(u.group_id,u.node_id,u.call_id)
CROSS JOIN LATERAL jsonb_array_elements(e.results) WITH ORDINALITY AS r(value,position)
JOIN mash.machines holder ON (holder.group_id,holder.node_id)=(e.group_id,r.value->>'node')
WHERE holder.node_id = ANY ((SELECT nodes FROM mash_analytics_v1.authorized_scope())::text[]);
GRANT SELECT ON mash_analytics_v1.usage_client_results TO mash_analytics_reader;

-- Link service reads to the originating local usage call. Old events and
-- clients have no ID. No history or search certification changes.
CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog'
    AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '37' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

ALTER TABLE mash.usage_events ADD COLUMN call_id text;

CREATE OR REPLACE VIEW mash_analytics_v1.usage WITH (security_barrier='true') AS
 SELECT u.group_id,
    u.node_id,
    machine.instance AS source_id,
    u.id,
    to_timestamp(((u.occurred_at)::double precision / (1000)::double precision)) AS occurred_at,
    u.operation,
    u.caller,
    u.client,
    u.client_version,
    u.mash_version,
    u.caller_session,
    u.query,
    (u.parameters)::text AS parameters,
    u.outcome,
    u.error_kind,
    u.result_count,
    u.latency_ms,
    u.call_id
   FROM (mash.usage_events u
     JOIN mash.machines machine USING (group_id, node_id))
  WHERE ((u.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))) AND (u.node_id = ANY (( SELECT authorized_scope.nodes
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))::text[])));

-- Analytical SQL authenticates with its own restricted database login.
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_catalog.pg_roles WHERE rolname='mash_analytics_reader') THEN
        CREATE ROLE mash_analytics_reader LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE
            NOREPLICATION NOBYPASSRLS;
    END IF;
    IF EXISTS (SELECT 1 FROM pg_catalog.pg_roles WHERE rolname='mash_analytics_reader'
               AND (rolsuper OR rolcreatedb OR rolcreaterole OR rolreplication OR rolbypassrls))
       OR EXISTS (SELECT 1 FROM pg_catalog.pg_auth_members
                  WHERE member='mash_analytics_reader'::regrole) THEN
        RAISE EXCEPTION 'mash_analytics_reader must be a restricted role without memberships';
    END IF;
    -- This membership exposes only reader-session statistics to the owner.
    -- It does not grant the reader any owner privileges.
    IF NOT pg_catalog.pg_has_role(current_user,'mash_analytics_reader','USAGE') THEN
        EXECUTE format('GRANT mash_analytics_reader TO %I WITH INHERIT TRUE, SET FALSE',current_user);
    END IF;
END
$$;

CREATE TABLE mash.analytics_identity (
    singleton boolean PRIMARY KEY DEFAULT true CHECK(singleton),
    id uuid NOT NULL DEFAULT gen_random_uuid()
);
INSERT INTO mash.analytics_identity DEFAULT VALUES;

CREATE TABLE mash.analytics_context (
    backend_pid integer PRIMARY KEY,
    backend_start timestamptz NOT NULL,
    transaction_start timestamptz NOT NULL,
    request_id text NOT NULL,
    group_id text NOT NULL,
    nodes text[] NOT NULL,
    expires_at timestamptz NOT NULL
);
REVOKE ALL ON mash.analytics_identity,mash.analytics_context FROM PUBLIC,mash_analytics_reader;

CREATE FUNCTION mash_analytics_v1.authorized_scope()
RETURNS TABLE(group_id text,nodes text[])
LANGUAGE sql VOLATILE SECURITY DEFINER
SET search_path=pg_catalog,pg_temp ROWS 1
AS $$
    SELECT c.group_id,c.nodes
    FROM mash.analytics_context c
    JOIN pg_catalog.pg_stat_activity a
      ON a.pid=c.backend_pid AND a.backend_start=c.backend_start
         AND a.xact_start=c.transaction_start
    WHERE a.pid=pg_catalog.pg_backend_pid()
      AND a.datname=pg_catalog.current_database()
      AND a.usename='mash_analytics_reader'
      AND session_user='mash_analytics_reader'
      AND c.expires_at>pg_catalog.clock_timestamp()
$$;
REVOKE ALL ON FUNCTION mash_analytics_v1.authorized_scope() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION mash_analytics_v1.authorized_scope() TO mash_analytics_reader;

CREATE VIEW mash_analytics_v1.database_identity AS SELECT id FROM mash.analytics_identity;

CREATE VIEW mash_analytics_v1.sources WITH (security_barrier=true) AS
SELECT m.group_id,m.node_id,m.instance,m.revision,m.record_revision,m.head
FROM mash.machines m CROSS JOIN mash_analytics_v1.authorized_scope() s
WHERE m.group_id=s.group_id AND m.node_id=ANY(s.nodes);

CREATE OR REPLACE VIEW mash_analytics_v1.chats WITH (security_barrier=true) AS
SELECT c.group_id,c.node_id,m.instance AS source_id,c.id,c.provider AS agent,
       c.display_title AS title,c.display_project AS project,c.display_repository AS repository,
       to_timestamp(c.created_at::double precision / 1000) AS started_at,
       to_timestamp(c.updated_at::double precision / 1000) AS updated_at,
       c.subagent IS NOT NULL AS is_subagent
FROM mash.chats c JOIN mash.machines m USING(group_id,node_id)
CROSS JOIN mash_analytics_v1.authorized_scope() s
WHERE c.group_id=s.group_id AND c.node_id=ANY(s.nodes)
  AND NOT EXISTS (SELECT 1 FROM mash.tombstones t
                  WHERE (t.group_id,t.node_id,t.chat_id)=(c.group_id,c.node_id,c.id));

CREATE OR REPLACE VIEW mash_analytics_v1.memories WITH (security_barrier=true) AS
SELECT r.group_id,r.node_id,machine.instance AS source_id,r.id,r.kind,
       r.display_scope AS scope,r.revision,v.display_body->>'statement' AS body,
       to_timestamp(v.recorded_at::double precision / 1000) AS recorded_at
FROM mash.records r JOIN mash.machines machine USING(group_id,node_id)
JOIN mash.record_revisions v
  ON (v.group_id,v.node_id,v.record_id,v.revision)=(r.group_id,r.node_id,r.id,r.revision)
CROSS JOIN mash_analytics_v1.authorized_scope() s
WHERE r.group_id=s.group_id AND r.node_id=ANY(s.nodes)
  AND NOT r.forgotten AND NOT EXISTS (
    SELECT 1 FROM mash.record_evidence e
    LEFT JOIN mash.messages m
      ON (m.group_id,m.node_id,m.chat_id,m.id)=(e.group_id,e.node_id,e.chat_id,e.message_id)
    WHERE (e.group_id,e.node_id,e.record_id,e.revision)=(r.group_id,r.node_id,r.id,r.revision)
      AND (m.id IS NULL OR m.content_fingerprint<>e.fingerprint
           OR strpos(m.content,e.quote)=0
           OR (e.source_role IS NOT NULL AND m.role<>e.source_role)
           OR EXISTS (SELECT 1 FROM mash.tombstones t
                      WHERE (t.group_id,t.node_id,t.chat_id)=(e.group_id,e.node_id,e.chat_id)))
);
ALTER VIEW mash_analytics_v1.messages SET (security_barrier=true);
ALTER VIEW mash_analytics_v1.turns SET (security_barrier=true);
ALTER VIEW mash_analytics_v1.tool_calls SET (security_barrier=true);
ALTER VIEW mash_analytics_v1.evidence SET (security_barrier=true);
GRANT USAGE ON SCHEMA mash_analytics_v1 TO mash_analytics_reader;
GRANT SELECT ON ALL TABLES IN SCHEMA mash_analytics_v1 TO mash_analytics_reader;

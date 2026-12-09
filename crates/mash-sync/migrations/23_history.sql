-- Mash's history schema, created in one step on stock PostgreSQL. It is
-- schema 23: releases through 0.4 reached schema 22 in separate steps on
-- TimescaleDB, and a database that records one of those is refused untouched
-- (src/history/earlier.rs). Later changes are new migrations after this one.
--
-- The statements are in dependency order as pg_dump writes them, with every
-- name qualified, so they do not depend on the session's search path.
-- Functions may name objects that are created further down.
SET LOCAL check_function_bodies = false;

CREATE SCHEMA mash;

CREATE SCHEMA mash_analytics_v1;

CREATE FUNCTION mash.require_current_writer() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path TO 'pg_catalog'
    AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '23' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

CREATE FUNCTION mash_analytics_v1.authorized_scope() RETURNS TABLE(group_id text, nodes text[])
    LANGUAGE sql STABLE SECURITY DEFINER ROWS 1
    SET search_path TO 'pg_catalog', 'pg_temp'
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
      AND c.expires_at>pg_catalog.statement_timestamp()
$$;

CREATE TABLE mash.analytics_context (
    backend_pid integer NOT NULL,
    backend_start timestamp with time zone NOT NULL,
    transaction_start timestamp with time zone NOT NULL,
    request_id text NOT NULL,
    group_id text NOT NULL,
    nodes text[] NOT NULL,
    expires_at timestamp with time zone NOT NULL
);

CREATE TABLE mash.analytics_identity (
    singleton boolean DEFAULT true NOT NULL,
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    CONSTRAINT analytics_identity_singleton_check CHECK (singleton)
);

CREATE TABLE mash.archive_imports (
    group_id text NOT NULL,
    node_id text NOT NULL,
    operation_id text NOT NULL,
    request_digest text NOT NULL,
    result jsonb NOT NULL
);

CREATE TABLE mash.attachments (
    group_id text NOT NULL,
    node_id text NOT NULL,
    digest text NOT NULL,
    content bytea NOT NULL,
    CONSTRAINT attachments_content_check CHECK ((octet_length(content) <= 4194304))
);

CREATE TABLE mash.machines (
    group_id text NOT NULL,
    node_id text NOT NULL,
    instance text NOT NULL,
    revision bigint DEFAULT 0 NOT NULL,
    version text DEFAULT ''::text NOT NULL,
    head jsonb,
    record_owner text NOT NULL,
    ingestion_instance text,
    ingestion_sequence bigint DEFAULT 0 NOT NULL,
    record_revision bigint DEFAULT 0 NOT NULL,
    CONSTRAINT machines_group_id_check CHECK ((group_id <> ''::text)),
    CONSTRAINT machines_ingestion_sequence_check CHECK ((ingestion_sequence >= 0)),
    CONSTRAINT machines_instance_check CHECK ((instance <> ''::text)),
    CONSTRAINT machines_node_id_check CHECK ((node_id <> ''::text)),
    CONSTRAINT machines_record_owner_check CHECK ((record_owner <> ''::text)),
    CONSTRAINT machines_record_revision_check CHECK ((record_revision >= 0)),
    CONSTRAINT machines_revision_check CHECK ((revision >= 0))
);

CREATE TABLE mash.message_analytics (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL,
    chat_id text NOT NULL,
    ordinal bigint NOT NULL,
    role text NOT NULL,
    context_parent text,
    turn_id text,
    created_at bigint,
    content_fingerprint text DEFAULT ''::text NOT NULL,
    analytical_nul boolean DEFAULT false NOT NULL,
    model_id text,
    requested_model_id text,
    dialogue_characters bigint NOT NULL,
    has_dialogue boolean NOT NULL,
    projection_present boolean NOT NULL,
    partition_key bigint NOT NULL,
    CONSTRAINT message_analytics_check CHECK ((partition_key = COALESCE(created_at, (0)::bigint))),
    CONSTRAINT message_metadata_check CHECK (((context_parent IS NULL) OR (context_parent <> id))),
    CONSTRAINT message_metadata_dialogue_characters_check CHECK ((dialogue_characters >= 0)),
    CONSTRAINT message_metadata_id_check CHECK ((id <> ''::text)),
    CONSTRAINT message_metadata_ordinal_check CHECK ((ordinal >= 0))
);

CREATE TABLE mash.tombstones (
    group_id text NOT NULL,
    node_id text NOT NULL,
    provider text NOT NULL,
    chat_id text NOT NULL,
    forgotten_at bigint NOT NULL
);

CREATE VIEW mash.authorized_message_analytics WITH (security_barrier='true') AS
 SELECT m.group_id,
    m.node_id,
    machine.instance AS source_id,
    m.id,
    m.chat_id,
    m.turn_id,
    m.ordinal,
    m.role,
    to_timestamp(((m.created_at)::double precision / (1000)::double precision)) AS created_at,
    m.model_id,
    m.requested_model_id,
    m.created_at AS created_at_ms,
    m.analytical_nul,
    m.dialogue_characters,
    m.has_dialogue,
    m.partition_key
   FROM (mash.message_analytics m
     JOIN mash.machines machine USING (group_id, node_id))
  WHERE ((m.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))) AND (m.node_id = ANY (( SELECT authorized_scope.nodes
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))::text[])) AND (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones t
          WHERE ((t.group_id = m.group_id) AND (t.node_id = m.node_id) AND (t.chat_id = m.chat_id))))));

CREATE TABLE mash.chats (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL,
    provider text NOT NULL,
    title bytea,
    project bytea,
    repository bytea,
    created_at bigint,
    updated_at bigint,
    enrichment json,
    subagent json,
    ssh_copy boolean DEFAULT false NOT NULL,
    fingerprint text DEFAULT ''::text NOT NULL,
    display_title text,
    display_project text,
    display_repository text,
    source_session text,
    parent_chat_id text,
    analytical_nul boolean DEFAULT false NOT NULL,
    CONSTRAINT chats_id_check CHECK ((id <> ''::text)),
    CONSTRAINT chats_provider_check CHECK ((provider = ANY (ARRAY['claude-code'::text, 'codex'::text, 'opencode'::text, 'copilot'::text, 'cursor'::text, 'antigravity'::text])))
);

CREATE TABLE mash.ingestion_attachments (
    group_id text NOT NULL,
    node_id text NOT NULL,
    attempt_id text NOT NULL,
    digest text NOT NULL,
    content bytea NOT NULL,
    CONSTRAINT ingestion_attachments_content_check CHECK ((octet_length(content) <= 4194304))
);

CREATE TABLE mash.ingestion_attempts (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL,
    scan_id text NOT NULL,
    provider text NOT NULL,
    source_key text NOT NULL,
    stamp jsonb NOT NULL,
    metadata json,
    messages bigint DEFAULT 0 NOT NULL,
    bytes bigint DEFAULT 0 NOT NULL,
    chat_id text NOT NULL,
    CONSTRAINT ingestion_attempts_bytes_check CHECK ((bytes >= 0)),
    CONSTRAINT ingestion_attempts_messages_check CHECK ((messages >= 0))
);

CREATE TABLE mash.ingestion_lineage (
    group_id text NOT NULL,
    node_id text NOT NULL,
    attempt_id text NOT NULL,
    message_id text NOT NULL,
    parent_id text
);

CREATE TABLE mash.ingestion_messages (
    group_id text NOT NULL,
    node_id text NOT NULL,
    attempt_id text NOT NULL,
    ordinal bigint NOT NULL,
    message_id text NOT NULL,
    message json NOT NULL,
    attachment_digests text[] DEFAULT '{}'::text[] NOT NULL,
    CONSTRAINT ingestion_messages_ordinal_check CHECK ((ordinal >= 0))
);

CREATE TABLE mash.ingestion_receipts (
    group_id text NOT NULL,
    node_id text NOT NULL,
    operation_id text NOT NULL,
    request_digest text NOT NULL,
    revision bigint NOT NULL,
    result jsonb NOT NULL,
    committed_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT ingestion_receipts_operation_id_check CHECK ((operation_id <> ''::text)),
    CONSTRAINT ingestion_receipts_revision_check CHECK ((revision >= 0))
);

CREATE TABLE mash.ingestion_scans (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL,
    provider text NOT NULL,
    interpretation_version integer NOT NULL,
    authoritative boolean NOT NULL,
    cutoff_modified_ns bigint,
    complete boolean,
    start_sequence bigint NOT NULL,
    CONSTRAINT ingestion_scans_interpretation_version_check CHECK ((interpretation_version > 0))
);

CREATE TABLE mash.message_payloads (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL,
    content bytea NOT NULL,
    projection bytea NOT NULL,
    tools json DEFAULT '{}'::jsonb NOT NULL,
    attachments json DEFAULT '[]'::jsonb NOT NULL,
    display_content text DEFAULT ''::text NOT NULL,
    display_projection text DEFAULT ''::text NOT NULL,
    display_tools jsonb DEFAULT '{}'::jsonb NOT NULL,
    display_attachments jsonb DEFAULT '[]'::jsonb NOT NULL,
    CONSTRAINT messages_id_check CHECK ((id <> ''::text))
);

CREATE TABLE mash.messages (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL,
    chat_id text NOT NULL,
    ordinal bigint NOT NULL,
    role text NOT NULL,
    context_parent text,
    turn_id text,
    created_at bigint,
    content_fingerprint text DEFAULT ''::text NOT NULL,
    analytical_nul boolean DEFAULT false NOT NULL,
    model_id text,
    requested_model_id text,
    dialogue_characters bigint NOT NULL,
    has_dialogue boolean NOT NULL,
    projection_present boolean NOT NULL,
    CONSTRAINT message_metadata_check CHECK (((context_parent IS NULL) OR (context_parent <> id))),
    CONSTRAINT message_metadata_dialogue_characters_check CHECK ((dialogue_characters >= 0)),
    CONSTRAINT message_metadata_id_check CHECK ((id <> ''::text)),
    CONSTRAINT message_metadata_ordinal_check CHECK ((ordinal >= 0))
);

CREATE VIEW mash.message_details AS
 SELECT m.group_id,
    m.node_id,
    m.id,
    m.chat_id,
    m.ordinal,
    m.role,
    m.context_parent,
    m.turn_id,
    m.created_at,
    m.content_fingerprint,
    m.analytical_nul,
    m.model_id,
    m.requested_model_id,
    m.dialogue_characters,
    m.has_dialogue,
    m.projection_present,
    p.content,
    p.projection,
    p.tools,
    p.attachments,
    p.display_content,
    p.display_projection,
    p.display_tools,
    p.display_attachments
   FROM (mash.messages m
     LEFT JOIN mash.message_payloads p USING (group_id, node_id, id));

CREATE TABLE mash.record_checkpoints (
    group_id text NOT NULL,
    node_id text NOT NULL,
    scope text NOT NULL,
    chat_id text NOT NULL,
    source_fingerprint text NOT NULL
);

CREATE TABLE mash.record_confirmations (
    group_id text NOT NULL,
    node_id text NOT NULL,
    record_id text NOT NULL,
    revision bigint NOT NULL,
    message_id text NOT NULL,
    confirmed_at bigint NOT NULL
);

CREATE TABLE mash.record_evidence (
    group_id text NOT NULL,
    node_id text NOT NULL,
    record_id text NOT NULL,
    revision bigint NOT NULL,
    "position" integer NOT NULL,
    chat_id text NOT NULL,
    message_id text NOT NULL,
    fingerprint text NOT NULL,
    quote bytea NOT NULL,
    purpose text,
    source_role text,
    display_quote text DEFAULT ''::text NOT NULL,
    CONSTRAINT record_evidence_position_check CHECK (("position" >= 0)),
    CONSTRAINT record_evidence_purpose_check CHECK ((purpose = ANY (ARRAY['context'::text, 'endorsement'::text, 'report'::text]))),
    CONSTRAINT record_evidence_quote_check CHECK ((octet_length(quote) > 0))
);

CREATE TABLE mash.record_extractions (
    group_id text NOT NULL,
    node_id text NOT NULL,
    operation_id text NOT NULL,
    request_digest text NOT NULL,
    result jsonb NOT NULL
);

CREATE TABLE mash.record_links (
    group_id text NOT NULL,
    node_id text NOT NULL,
    source_id text NOT NULL,
    target_id text NOT NULL,
    relation text NOT NULL,
    CONSTRAINT record_links_check CHECK ((source_id <> target_id)),
    CONSTRAINT record_links_relation_check CHECK ((relation = ANY (ARRAY['supersedes'::text, 'supports'::text, 'contradicts'::text])))
);

CREATE TABLE mash.record_operations (
    group_id text NOT NULL,
    node_id text NOT NULL,
    operation_id text NOT NULL,
    request_digest text NOT NULL,
    result jsonb NOT NULL
);

CREATE TABLE mash.record_revisions (
    group_id text NOT NULL,
    node_id text NOT NULL,
    record_id text NOT NULL,
    revision bigint NOT NULL,
    body json NOT NULL,
    recorded_at bigint NOT NULL,
    display_body jsonb DEFAULT '{}'::jsonb NOT NULL,
    analytical_nul boolean DEFAULT false NOT NULL,
    statement_lower bytea NOT NULL,
    CONSTRAINT record_revisions_revision_check CHECK ((revision > 0))
);

CREATE TABLE mash.records (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL,
    owner text NOT NULL,
    kind text NOT NULL,
    scope text NOT NULL,
    revision bigint NOT NULL,
    forgotten boolean DEFAULT false NOT NULL,
    display_scope text DEFAULT ''::text NOT NULL,
    analytical_nul boolean DEFAULT false NOT NULL,
    CONSTRAINT records_id_check CHECK ((id <> ''::text)),
    CONSTRAINT records_kind_check CHECK ((kind = ANY (ARRAY['decision'::text, 'preference'::text, 'note'::text]))),
    CONSTRAINT records_owner_check CHECK ((owner <> ''::text)),
    CONSTRAINT records_revision_check CHECK ((revision > 0))
);

CREATE TABLE mash.scan_sources (
    group_id text NOT NULL,
    node_id text NOT NULL,
    scan_id text NOT NULL,
    source_key text NOT NULL,
    rejected boolean NOT NULL
);

CREATE TABLE mash.source_contributions (
    group_id text NOT NULL,
    node_id text NOT NULL,
    provider text NOT NULL,
    source_key text NOT NULL,
    chat_id text,
    metadata json,
    stamp jsonb NOT NULL,
    modified_ns bigint NOT NULL,
    interpretation_version integer NOT NULL,
    CONSTRAINT contribution_metadata_presence CHECK (((chat_id IS NULL) = (metadata IS NULL)))
);

CREATE TABLE mash.source_lineage (
    group_id text NOT NULL,
    node_id text NOT NULL,
    provider text NOT NULL,
    source_key text NOT NULL,
    message_id text NOT NULL,
    parent_id text
);

CREATE TABLE mash.source_messages (
    group_id text NOT NULL,
    node_id text NOT NULL,
    provider text NOT NULL,
    source_key text NOT NULL,
    ordinal bigint NOT NULL,
    message_id text NOT NULL,
    message json NOT NULL,
    attachment_digests text[] DEFAULT '{}'::text[] NOT NULL,
    CONSTRAINT source_messages_ordinal_check CHECK ((ordinal >= 0))
);

CREATE TABLE mash.source_rejections (
    group_id text NOT NULL,
    node_id text NOT NULL,
    provider text NOT NULL,
    source_key text NOT NULL,
    modified_ns bigint NOT NULL
);

CREATE TABLE mash.tool_activity (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL,
    chat_id text NOT NULL,
    turn_id text,
    call_id text,
    tool_name text,
    tool_kind text,
    call_message_id text,
    result_message_id text,
    status text,
    duration_ms numeric(20,0),
    started_at bigint,
    completed_at bigint,
    duration_source text,
    duration_message_id text,
    pairing_status text NOT NULL,
    duration_status text NOT NULL,
    call_execution jsonb,
    result_execution jsonb,
    call_created_at bigint,
    call_turn_id text,
    result_created_at bigint,
    result_turn_id text,
    CONSTRAINT tool_activity_duration_ms_check CHECK (((duration_ms >= (0)::numeric) AND (duration_ms <= '18446744073709551615'::numeric))),
    CONSTRAINT tool_activity_duration_source_check CHECK ((duration_source = ANY (ARRAY['provider'::text, 'execution_boundaries'::text, 'message_boundaries'::text]))),
    CONSTRAINT tool_activity_duration_status_check CHECK ((duration_status = ANY (ARRAY['measured'::text, 'derived'::text, 'missing'::text, 'ambiguous'::text]))),
    CONSTRAINT tool_activity_pairing_status_check CHECK ((pairing_status = ANY (ARRAY['paired'::text, 'call_only'::text, 'result_only'::text, 'ambiguous'::text])))
);

CREATE TABLE mash.turns (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL,
    chat_id text NOT NULL,
    revision text NOT NULL,
    boundary text NOT NULL,
    closed boolean NOT NULL,
    created_at bigint,
    updated_at bigint,
    CONSTRAINT turns_boundary_check CHECK ((boundary = ANY (ARRAY['start'::text, 'user_reply'::text, 'branch'::text, 'orphan'::text]))),
    CONSTRAINT turns_id_check CHECK ((id <> ''::text))
);

CREATE VIEW mash_analytics_v1.chats WITH (security_barrier='true') AS
 SELECT c.group_id,
    c.node_id,
    m.instance AS source_id,
    c.id,
    c.provider AS agent,
    c.display_title AS title,
    c.display_project AS project,
    c.display_repository AS repository,
    to_timestamp(((c.created_at)::double precision / (1000)::double precision)) AS started_at,
    to_timestamp(((c.updated_at)::double precision / (1000)::double precision)) AS updated_at,
    (c.subagent IS NOT NULL) AS is_subagent,
    c.analytical_nul
   FROM (mash.chats c
     JOIN mash.machines m USING (group_id, node_id))
  WHERE ((c.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))) AND (c.node_id = ANY (( SELECT authorized_scope.nodes
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))::text[])) AND (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones t
          WHERE ((t.group_id = c.group_id) AND (t.node_id = c.node_id) AND (t.chat_id = c.id))))));

CREATE VIEW mash_analytics_v1.database_identity AS
 SELECT id
   FROM mash.analytics_identity;

CREATE VIEW mash_analytics_v1.memories WITH (security_barrier='true') AS
 SELECT r.group_id,
    r.node_id,
    machine.instance AS source_id,
    r.id,
    r.kind,
    r.display_scope AS scope,
    r.revision,
    (v.display_body ->> 'statement'::text) AS body,
    to_timestamp(((v.recorded_at)::double precision / (1000)::double precision)) AS recorded_at,
    (r.analytical_nul OR v.analytical_nul) AS analytical_nul
   FROM (((mash.records r
     JOIN mash.machines machine USING (group_id, node_id))
     JOIN mash.record_revisions v ON (((v.group_id = r.group_id) AND (v.node_id = r.node_id) AND (v.record_id = r.id) AND (v.revision = r.revision))))
     CROSS JOIN mash_analytics_v1.authorized_scope() s(group_id, nodes))
  WHERE ((r.group_id = s.group_id) AND (r.node_id = ANY (s.nodes)) AND (NOT r.forgotten) AND (NOT (EXISTS ( SELECT 1
           FROM (mash.record_evidence e
             LEFT JOIN mash.message_details m ON (((m.group_id = e.group_id) AND (m.node_id = e.node_id) AND (m.chat_id = e.chat_id) AND (m.id = e.message_id))))
          WHERE (((e.group_id = r.group_id) AND (e.node_id = r.node_id) AND (e.record_id = r.id) AND (e.revision = r.revision)) AND ((m.id IS NULL) OR (m.content_fingerprint <> e.fingerprint) OR (m.content IS NULL) OR (POSITION((e.quote) IN (m.content)) = 0) OR ((e.source_role IS NOT NULL) AND (m.role <> e.source_role)) OR (EXISTS ( SELECT 1
                   FROM mash.tombstones t
                  WHERE ((t.group_id = e.group_id) AND (t.node_id = e.node_id) AND (t.chat_id = e.chat_id))))))))));

CREATE VIEW mash_analytics_v1.evidence WITH (security_barrier='true') AS
 SELECT e.group_id,
    e.node_id,
    r.source_id,
    e.record_id,
    e.revision,
    e.chat_id,
    e.message_id,
    e.display_quote AS quote
   FROM (mash.record_evidence e
     JOIN mash_analytics_v1.memories r ON (((r.group_id = e.group_id) AND (r.node_id = e.node_id) AND (r.id = e.record_id) AND (r.revision = e.revision))));

CREATE VIEW mash_analytics_v1.message_analytics WITH (security_barrier='false') AS
 SELECT group_id,
    node_id,
    source_id,
    id,
    chat_id,
    turn_id,
    ordinal,
    role,
    ( SELECT p.display_content
           FROM mash.message_payloads p
          WHERE ((p.group_id = m.group_id) AND (p.node_id = m.node_id) AND (p.id = m.id))) AS content,
    ( SELECT p.display_projection
           FROM mash.message_payloads p
          WHERE ((p.group_id = m.group_id) AND (p.node_id = m.node_id) AND (p.id = m.id))) AS dialogue_text,
    created_at,
    model_id,
    requested_model_id,
    created_at_ms,
    analytical_nul,
    dialogue_characters,
    has_dialogue,
    partition_key
   FROM mash.authorized_message_analytics m;

CREATE VIEW mash_analytics_v1.messages WITH (security_barrier='true') AS
 SELECT m.group_id,
    m.node_id,
    machine.instance AS source_id,
    m.id,
    m.chat_id,
    m.turn_id,
    m.ordinal,
    m.role,
    p.display_content AS content,
    p.display_projection AS dialogue_text,
    to_timestamp(((m.created_at)::double precision / (1000)::double precision)) AS created_at,
    m.model_id,
    m.requested_model_id,
    m.created_at AS created_at_ms,
    m.analytical_nul,
    m.dialogue_characters,
    m.has_dialogue
   FROM ((mash.messages m
     JOIN mash.machines machine USING (group_id, node_id))
     LEFT JOIN mash.message_payloads p USING (group_id, node_id, id))
  WHERE ((m.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))) AND (m.node_id = ANY (( SELECT authorized_scope.nodes
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))::text[])) AND (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones t
          WHERE ((t.group_id = m.group_id) AND (t.node_id = m.node_id) AND (t.chat_id = m.chat_id))))));

CREATE VIEW mash_analytics_v1.sources WITH (security_barrier='true') AS
 SELECT m.group_id,
    m.node_id,
    m.instance,
    m.revision,
    m.record_revision,
    m.head
   FROM (mash.machines m
     CROSS JOIN mash_analytics_v1.authorized_scope() s(group_id, nodes))
  WHERE ((m.group_id = s.group_id) AND (m.node_id = ANY (s.nodes)));

CREATE VIEW mash_analytics_v1.tool_calls WITH (security_barrier='true') AS
 SELECT t.group_id,
    t.node_id,
    machine.instance AS source_id,
    t.id,
    t.chat_id,
    t.turn_id,
    t.call_id,
    t.tool_name,
    t.tool_kind,
    t.call_message_id,
    t.result_message_id,
    t.status,
    t.duration_ms,
    to_timestamp(((t.started_at)::double precision / (1000)::double precision)) AS started_at,
    to_timestamp(((t.completed_at)::double precision / (1000)::double precision)) AS completed_at,
    t.duration_source,
    t.duration_message_id,
    t.pairing_status,
    t.duration_status,
    t.call_execution,
    t.result_execution,
    t.call_created_at,
    t.call_turn_id,
    t.result_created_at,
    t.result_turn_id
   FROM (mash.tool_activity t
     JOIN mash.machines machine USING (group_id, node_id))
  WHERE ((t.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))) AND (t.node_id = ANY (( SELECT authorized_scope.nodes
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))::text[])) AND (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones forgotten
          WHERE ((forgotten.group_id = t.group_id) AND (forgotten.node_id = t.node_id) AND (forgotten.chat_id = t.chat_id))))));

CREATE VIEW mash_analytics_v1.turns WITH (security_barrier='true') AS
 SELECT t.group_id,
    t.node_id,
    machine.instance AS source_id,
    t.id,
    t.chat_id,
    t.revision,
    t.boundary,
    t.closed,
    to_timestamp(((t.created_at)::double precision / (1000)::double precision)) AS created_at,
    to_timestamp(((t.updated_at)::double precision / (1000)::double precision)) AS updated_at
   FROM (mash.turns t
     JOIN mash.machines machine USING (group_id, node_id))
  WHERE ((t.group_id = ( SELECT authorized_scope.group_id
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))) AND (t.node_id = ANY (( SELECT authorized_scope.nodes
           FROM mash_analytics_v1.authorized_scope() authorized_scope(group_id, nodes))::text[])) AND (NOT (EXISTS ( SELECT 1
           FROM mash.tombstones forgotten
          WHERE ((forgotten.group_id = t.group_id) AND (forgotten.node_id = t.node_id) AND (forgotten.chat_id = t.chat_id))))));

ALTER TABLE ONLY mash.analytics_context
    ADD CONSTRAINT analytics_context_pkey PRIMARY KEY (backend_pid);

ALTER TABLE ONLY mash.analytics_identity
    ADD CONSTRAINT analytics_identity_pkey PRIMARY KEY (singleton);

ALTER TABLE ONLY mash.archive_imports
    ADD CONSTRAINT archive_imports_pkey PRIMARY KEY (group_id, node_id, operation_id);

ALTER TABLE ONLY mash.attachments
    ADD CONSTRAINT attachments_pkey PRIMARY KEY (group_id, node_id, digest);

ALTER TABLE ONLY mash.chats
    ADD CONSTRAINT chats_pkey PRIMARY KEY (group_id, node_id, id);

ALTER TABLE ONLY mash.ingestion_attachments
    ADD CONSTRAINT ingestion_attachments_pkey PRIMARY KEY (group_id, node_id, attempt_id, digest);

ALTER TABLE ONLY mash.ingestion_attempts
    ADD CONSTRAINT ingestion_attempts_group_id_node_id_key UNIQUE (group_id, node_id);

ALTER TABLE ONLY mash.ingestion_attempts
    ADD CONSTRAINT ingestion_attempts_pkey PRIMARY KEY (group_id, node_id, id);

ALTER TABLE ONLY mash.ingestion_lineage
    ADD CONSTRAINT ingestion_lineage_pkey PRIMARY KEY (group_id, node_id, attempt_id, message_id);

ALTER TABLE ONLY mash.ingestion_messages
    ADD CONSTRAINT ingestion_messages_group_id_node_id_attempt_id_message_id_key UNIQUE (group_id, node_id, attempt_id, message_id);

ALTER TABLE ONLY mash.ingestion_messages
    ADD CONSTRAINT ingestion_messages_pkey PRIMARY KEY (group_id, node_id, attempt_id, ordinal);

ALTER TABLE ONLY mash.ingestion_receipts
    ADD CONSTRAINT ingestion_receipts_pkey PRIMARY KEY (group_id, node_id, operation_id);

ALTER TABLE ONLY mash.ingestion_scans
    ADD CONSTRAINT ingestion_scans_pkey PRIMARY KEY (group_id, node_id, id);

ALTER TABLE ONLY mash.machines
    ADD CONSTRAINT machines_pkey PRIMARY KEY (group_id, node_id);

ALTER TABLE ONLY mash.message_analytics
    ADD CONSTRAINT message_analytics_pkey PRIMARY KEY (group_id, node_id, id, partition_key);

ALTER TABLE ONLY mash.messages
    ADD CONSTRAINT message_metadata_group_id_node_id_chat_id_ordinal_key UNIQUE (group_id, node_id, chat_id, ordinal);

ALTER TABLE ONLY mash.message_payloads
    ADD CONSTRAINT message_payloads_pkey PRIMARY KEY (group_id, node_id, id);

ALTER TABLE ONLY mash.messages
    ADD CONSTRAINT messages_pkey PRIMARY KEY (group_id, node_id, id);

ALTER TABLE ONLY mash.record_checkpoints
    ADD CONSTRAINT record_checkpoints_pkey PRIMARY KEY (group_id, node_id, scope, chat_id);

ALTER TABLE ONLY mash.record_confirmations
    ADD CONSTRAINT record_confirmations_pkey PRIMARY KEY (group_id, node_id, record_id, revision, message_id);

ALTER TABLE ONLY mash.record_evidence
    ADD CONSTRAINT record_evidence_pkey PRIMARY KEY (group_id, node_id, record_id, revision, "position");

ALTER TABLE ONLY mash.record_extractions
    ADD CONSTRAINT record_extractions_pkey PRIMARY KEY (group_id, node_id, operation_id);

ALTER TABLE ONLY mash.record_links
    ADD CONSTRAINT record_links_pkey PRIMARY KEY (group_id, node_id, source_id, target_id, relation);

ALTER TABLE ONLY mash.record_operations
    ADD CONSTRAINT record_operations_pkey PRIMARY KEY (group_id, node_id, operation_id);

ALTER TABLE ONLY mash.record_revisions
    ADD CONSTRAINT record_revisions_pkey PRIMARY KEY (group_id, node_id, record_id, revision);

ALTER TABLE ONLY mash.records
    ADD CONSTRAINT records_pkey PRIMARY KEY (group_id, node_id, id);

ALTER TABLE ONLY mash.scan_sources
    ADD CONSTRAINT scan_sources_pkey PRIMARY KEY (group_id, node_id, scan_id, source_key);

ALTER TABLE ONLY mash.source_contributions
    ADD CONSTRAINT source_contributions_pkey PRIMARY KEY (group_id, node_id, provider, source_key);

ALTER TABLE ONLY mash.source_lineage
    ADD CONSTRAINT source_lineage_pkey PRIMARY KEY (group_id, node_id, provider, source_key, message_id);

ALTER TABLE ONLY mash.source_messages
    ADD CONSTRAINT source_messages_group_id_node_id_provider_source_key_messag_key UNIQUE (group_id, node_id, provider, source_key, message_id);

ALTER TABLE ONLY mash.source_messages
    ADD CONSTRAINT source_messages_pkey PRIMARY KEY (group_id, node_id, provider, source_key, ordinal);

ALTER TABLE ONLY mash.source_rejections
    ADD CONSTRAINT source_rejections_pkey PRIMARY KEY (group_id, node_id, provider, source_key);

ALTER TABLE ONLY mash.tombstones
    ADD CONSTRAINT tombstones_pkey PRIMARY KEY (group_id, node_id, provider, chat_id);

ALTER TABLE ONLY mash.tool_activity
    ADD CONSTRAINT tool_activity_pkey PRIMARY KEY (group_id, node_id, id);

ALTER TABLE ONLY mash.turns
    ADD CONSTRAINT turns_group_id_node_id_chat_id_id_key UNIQUE (group_id, node_id, chat_id, id);

ALTER TABLE ONLY mash.turns
    ADD CONSTRAINT turns_pkey PRIMARY KEY (group_id, node_id, id);

CREATE INDEX chats_parent ON mash.chats USING btree (group_id, node_id, parent_chat_id) WHERE (parent_chat_id IS NOT NULL);

CREATE INDEX chats_project ON mash.chats USING btree (group_id, project, node_id);

CREATE INDEX chats_provider ON mash.chats USING btree (group_id, provider, node_id);

CREATE INDEX chats_source_session ON mash.chats USING btree (group_id, node_id, source_session) WHERE (source_session IS NOT NULL);

CREATE INDEX message_analytics_chat ON mash.message_analytics USING btree (group_id, node_id, chat_id);

CREATE INDEX message_analytics_partition_key_idx ON mash.message_analytics USING btree (partition_key DESC);

CREATE INDEX messages_analytical_nul ON mash.messages USING btree (group_id, node_id, chat_id, created_at) WHERE analytical_nul;

CREATE INDEX messages_chat_role_time ON mash.messages USING btree (group_id, node_id, chat_id, role, created_at);

CREATE INDEX messages_time ON mash.messages USING btree (group_id, created_at, node_id) WHERE (created_at IS NOT NULL);

CREATE INDEX messages_turn ON mash.messages USING btree (group_id, node_id, turn_id) WHERE (turn_id IS NOT NULL);

CREATE INDEX messages_undated ON mash.messages USING btree (group_id, node_id, chat_id) WHERE (created_at IS NULL);

CREATE UNIQUE INDEX one_active_provider_scan ON mash.ingestion_scans USING btree (group_id, node_id, provider) WHERE (complete IS NULL);

CREATE INDEX record_evidence_chat ON mash.record_evidence USING btree (group_id, node_id, chat_id, record_id);

CREATE UNIQUE INDEX record_single_successor ON mash.record_links USING btree (group_id, node_id, target_id) WHERE (relation = 'supersedes'::text);

CREATE INDEX records_scope ON mash.records USING btree (group_id, node_id, owner, scope, kind);

CREATE INDEX source_contributions_chat ON mash.source_contributions USING btree (group_id, node_id, chat_id, source_key);

CREATE INDEX tool_activity_chat ON mash.tool_activity USING btree (group_id, node_id, chat_id);

CREATE INDEX tool_activity_time ON mash.tool_activity USING btree (group_id, started_at, node_id) WHERE (started_at IS NOT NULL);

CREATE TRIGGER current_writer BEFORE INSERT OR DELETE OR UPDATE OR TRUNCATE ON mash.chats FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

CREATE TRIGGER current_writer BEFORE INSERT OR DELETE OR UPDATE OR TRUNCATE ON mash.machines FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

CREATE TRIGGER current_writer BEFORE INSERT OR DELETE OR UPDATE OR TRUNCATE ON mash.messages FOR EACH STATEMENT EXECUTE FUNCTION mash.require_current_writer();

ALTER TABLE ONLY mash.archive_imports
    ADD CONSTRAINT archive_imports_group_id_node_id_fkey FOREIGN KEY (group_id, node_id) REFERENCES mash.machines(group_id, node_id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.attachments
    ADD CONSTRAINT attachments_group_id_node_id_fkey FOREIGN KEY (group_id, node_id) REFERENCES mash.machines(group_id, node_id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.chats
    ADD CONSTRAINT chats_group_id_node_id_fkey FOREIGN KEY (group_id, node_id) REFERENCES mash.machines(group_id, node_id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.ingestion_attachments
    ADD CONSTRAINT ingestion_attachments_group_id_node_id_attempt_id_fkey FOREIGN KEY (group_id, node_id, attempt_id) REFERENCES mash.ingestion_attempts(group_id, node_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.ingestion_attempts
    ADD CONSTRAINT ingestion_attempts_group_id_node_id_scan_id_fkey FOREIGN KEY (group_id, node_id, scan_id) REFERENCES mash.ingestion_scans(group_id, node_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.ingestion_lineage
    ADD CONSTRAINT ingestion_lineage_group_id_node_id_attempt_id_fkey FOREIGN KEY (group_id, node_id, attempt_id) REFERENCES mash.ingestion_attempts(group_id, node_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.ingestion_messages
    ADD CONSTRAINT ingestion_messages_group_id_node_id_attempt_id_fkey FOREIGN KEY (group_id, node_id, attempt_id) REFERENCES mash.ingestion_attempts(group_id, node_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.ingestion_receipts
    ADD CONSTRAINT ingestion_receipts_group_id_node_id_fkey FOREIGN KEY (group_id, node_id) REFERENCES mash.machines(group_id, node_id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.ingestion_scans
    ADD CONSTRAINT ingestion_scans_group_id_node_id_fkey FOREIGN KEY (group_id, node_id) REFERENCES mash.machines(group_id, node_id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.message_analytics
    ADD CONSTRAINT message_analytics_group_id_node_id_chat_id_fkey FOREIGN KEY (group_id, node_id, chat_id) REFERENCES mash.chats(group_id, node_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.messages
    ADD CONSTRAINT message_metadata_group_id_node_id_chat_id_fkey FOREIGN KEY (group_id, node_id, chat_id) REFERENCES mash.chats(group_id, node_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.messages
    ADD CONSTRAINT message_metadata_group_id_node_id_chat_id_turn_id_fkey FOREIGN KEY (group_id, node_id, chat_id, turn_id) REFERENCES mash.turns(group_id, node_id, chat_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY mash.message_payloads
    ADD CONSTRAINT message_payloads_group_id_node_id_id_fkey FOREIGN KEY (group_id, node_id, id) REFERENCES mash.messages(group_id, node_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.record_checkpoints
    ADD CONSTRAINT record_checkpoints_group_id_node_id_fkey FOREIGN KEY (group_id, node_id) REFERENCES mash.machines(group_id, node_id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.record_confirmations
    ADD CONSTRAINT record_confirmations_group_id_node_id_record_id_revision_fkey FOREIGN KEY (group_id, node_id, record_id, revision) REFERENCES mash.record_revisions(group_id, node_id, record_id, revision) ON DELETE CASCADE;

ALTER TABLE ONLY mash.record_evidence
    ADD CONSTRAINT record_evidence_group_id_node_id_record_id_revision_fkey FOREIGN KEY (group_id, node_id, record_id, revision) REFERENCES mash.record_revisions(group_id, node_id, record_id, revision) ON DELETE CASCADE;

ALTER TABLE ONLY mash.record_extractions
    ADD CONSTRAINT record_extractions_group_id_node_id_fkey FOREIGN KEY (group_id, node_id) REFERENCES mash.machines(group_id, node_id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.record_links
    ADD CONSTRAINT record_links_group_id_node_id_source_id_fkey FOREIGN KEY (group_id, node_id, source_id) REFERENCES mash.records(group_id, node_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.record_links
    ADD CONSTRAINT record_links_group_id_node_id_target_id_fkey FOREIGN KEY (group_id, node_id, target_id) REFERENCES mash.records(group_id, node_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.record_operations
    ADD CONSTRAINT record_operations_group_id_node_id_fkey FOREIGN KEY (group_id, node_id) REFERENCES mash.machines(group_id, node_id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.record_revisions
    ADD CONSTRAINT record_revisions_group_id_node_id_record_id_fkey FOREIGN KEY (group_id, node_id, record_id) REFERENCES mash.records(group_id, node_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.records
    ADD CONSTRAINT records_group_id_node_id_fkey FOREIGN KEY (group_id, node_id) REFERENCES mash.machines(group_id, node_id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.scan_sources
    ADD CONSTRAINT scan_sources_group_id_node_id_scan_id_fkey FOREIGN KEY (group_id, node_id, scan_id) REFERENCES mash.ingestion_scans(group_id, node_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.source_contributions
    ADD CONSTRAINT source_contributions_group_id_node_id_fkey FOREIGN KEY (group_id, node_id) REFERENCES mash.machines(group_id, node_id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.source_lineage
    ADD CONSTRAINT source_lineage_group_id_node_id_provider_source_key_fkey FOREIGN KEY (group_id, node_id, provider, source_key) REFERENCES mash.source_contributions(group_id, node_id, provider, source_key) ON DELETE CASCADE;

ALTER TABLE ONLY mash.source_messages
    ADD CONSTRAINT source_messages_group_id_node_id_provider_source_key_fkey FOREIGN KEY (group_id, node_id, provider, source_key) REFERENCES mash.source_contributions(group_id, node_id, provider, source_key) ON DELETE CASCADE;

ALTER TABLE ONLY mash.source_rejections
    ADD CONSTRAINT source_rejections_group_id_node_id_fkey FOREIGN KEY (group_id, node_id) REFERENCES mash.machines(group_id, node_id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.tombstones
    ADD CONSTRAINT tombstones_group_id_node_id_fkey FOREIGN KEY (group_id, node_id) REFERENCES mash.machines(group_id, node_id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.tool_activity
    ADD CONSTRAINT tool_activity_group_id_node_id_chat_id_fkey FOREIGN KEY (group_id, node_id, chat_id) REFERENCES mash.chats(group_id, node_id, id) ON DELETE CASCADE;

ALTER TABLE ONLY mash.tool_activity
    ADD CONSTRAINT tool_activity_group_id_node_id_chat_id_turn_id_fkey FOREIGN KEY (group_id, node_id, chat_id, turn_id) REFERENCES mash.turns(group_id, node_id, chat_id, id) DEFERRABLE INITIALLY DEFERRED;

ALTER TABLE ONLY mash.turns
    ADD CONSTRAINT turns_group_id_node_id_chat_id_fkey FOREIGN KEY (group_id, node_id, chat_id) REFERENCES mash.chats(group_id, node_id, id) ON DELETE CASCADE;

GRANT USAGE ON SCHEMA mash_analytics_v1 TO mash_analytics_reader;

REVOKE ALL ON FUNCTION mash.require_current_writer() FROM PUBLIC;

REVOKE ALL ON FUNCTION mash_analytics_v1.authorized_scope() FROM PUBLIC;
GRANT ALL ON FUNCTION mash_analytics_v1.authorized_scope() TO mash_analytics_reader;

GRANT SELECT ON TABLE mash_analytics_v1.chats TO mash_analytics_reader;

GRANT SELECT ON TABLE mash_analytics_v1.database_identity TO mash_analytics_reader;

GRANT SELECT ON TABLE mash_analytics_v1.memories TO mash_analytics_reader;

GRANT SELECT ON TABLE mash_analytics_v1.evidence TO mash_analytics_reader;

GRANT SELECT ON TABLE mash_analytics_v1.message_analytics TO mash_analytics_reader;

GRANT SELECT ON TABLE mash_analytics_v1.messages TO mash_analytics_reader;

GRANT SELECT ON TABLE mash_analytics_v1.sources TO mash_analytics_reader;

GRANT SELECT ON TABLE mash_analytics_v1.tool_calls TO mash_analytics_reader;

GRANT SELECT ON TABLE mash_analytics_v1.turns TO mash_analytics_reader;

-- The one row every database starts with: its analytics identity.
INSERT INTO mash.analytics_identity DEFAULT VALUES;

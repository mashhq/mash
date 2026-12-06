ALTER TABLE mash.machines ADD COLUMN ingestion_instance text;
ALTER TABLE mash.machines ADD COLUMN ingestion_sequence bigint NOT NULL DEFAULT 0 CHECK (ingestion_sequence >= 0);

CREATE TABLE mash.ingestion_scans (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL,
    provider text NOT NULL,
    interpretation_version integer NOT NULL CHECK (interpretation_version > 0),
    authoritative boolean NOT NULL,
    cutoff_modified_ns bigint,
    complete boolean,
    start_sequence bigint NOT NULL,
    PRIMARY KEY (group_id,node_id,id),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines ON DELETE CASCADE
);
CREATE UNIQUE INDEX one_active_provider_scan ON mash.ingestion_scans(group_id,node_id,provider) WHERE complete IS NULL;

CREATE TABLE mash.source_contributions (
    group_id text NOT NULL,
    node_id text NOT NULL,
    provider text NOT NULL,
    source_key text NOT NULL,
    chat_id text NOT NULL,
    metadata jsonb NOT NULL,
    stamp jsonb NOT NULL,
    modified_ns bigint NOT NULL,
    interpretation_version integer NOT NULL,
    PRIMARY KEY (group_id,node_id,provider,source_key),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines ON DELETE CASCADE
);
CREATE INDEX source_contributions_chat ON mash.source_contributions(group_id,node_id,chat_id,source_key);

CREATE TABLE mash.source_messages (
    group_id text NOT NULL,
    node_id text NOT NULL,
    provider text NOT NULL,
    source_key text NOT NULL,
    ordinal bigint NOT NULL CHECK (ordinal >= 0),
    message_id text NOT NULL,
    message jsonb NOT NULL,
    PRIMARY KEY (group_id,node_id,provider,source_key,ordinal),
    UNIQUE (group_id,node_id,provider,source_key,message_id),
    FOREIGN KEY (group_id,node_id,provider,source_key) REFERENCES mash.source_contributions ON DELETE CASCADE
);

CREATE TABLE mash.scan_sources (
    group_id text NOT NULL,
    node_id text NOT NULL,
    scan_id text NOT NULL,
    source_key text NOT NULL,
    rejected boolean NOT NULL,
    PRIMARY KEY (group_id,node_id,scan_id,source_key),
    FOREIGN KEY (group_id,node_id,scan_id) REFERENCES mash.ingestion_scans ON DELETE CASCADE
);

CREATE TABLE mash.ingestion_attempts (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL,
    scan_id text NOT NULL,
    provider text NOT NULL,
    source_key text NOT NULL,
    stamp jsonb NOT NULL,
    metadata jsonb NOT NULL,
    messages bigint NOT NULL DEFAULT 0 CHECK (messages >= 0),
    bytes bigint NOT NULL DEFAULT 0 CHECK (bytes >= 0),
    PRIMARY KEY (group_id,node_id,id),
    UNIQUE (group_id,node_id),
    FOREIGN KEY (group_id,node_id,scan_id) REFERENCES mash.ingestion_scans ON DELETE CASCADE
);

CREATE TABLE mash.ingestion_messages (
    group_id text NOT NULL,
    node_id text NOT NULL,
    attempt_id text NOT NULL,
    ordinal bigint NOT NULL CHECK (ordinal >= 0),
    message_id text NOT NULL,
    message jsonb NOT NULL,
    PRIMARY KEY (group_id,node_id,attempt_id,ordinal),
    UNIQUE (group_id,node_id,attempt_id,message_id),
    FOREIGN KEY (group_id,node_id,attempt_id) REFERENCES mash.ingestion_attempts ON DELETE CASCADE
);

CREATE TABLE mash.attachments (
    group_id text NOT NULL,
    node_id text NOT NULL,
    digest text NOT NULL,
    content bytea NOT NULL CHECK (octet_length(content) <= 4194304),
    PRIMARY KEY (group_id,node_id,digest),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines ON DELETE CASCADE
);

CREATE TABLE mash.ingestion_attachments (
    group_id text NOT NULL,
    node_id text NOT NULL,
    attempt_id text NOT NULL,
    digest text NOT NULL,
    content bytea NOT NULL CHECK (octet_length(content) <= 4194304),
    PRIMARY KEY (group_id,node_id,attempt_id,digest),
    FOREIGN KEY (group_id,node_id,attempt_id) REFERENCES mash.ingestion_attempts ON DELETE CASCADE
);

CREATE TABLE mash.source_lineage (
    group_id text NOT NULL,
    node_id text NOT NULL,
    provider text NOT NULL,
    source_key text NOT NULL,
    message_id text NOT NULL,
    parent_id text,
    PRIMARY KEY (group_id,node_id,provider,source_key,message_id),
    FOREIGN KEY (group_id,node_id,provider,source_key) REFERENCES mash.source_contributions ON DELETE CASCADE
);

CREATE TABLE mash.ingestion_lineage (
    group_id text NOT NULL,
    node_id text NOT NULL,
    attempt_id text NOT NULL,
    message_id text NOT NULL,
    parent_id text,
    PRIMARY KEY (group_id,node_id,attempt_id,message_id),
    FOREIGN KEY (group_id,node_id,attempt_id) REFERENCES mash.ingestion_attempts ON DELETE CASCADE
);

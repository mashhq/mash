CREATE SCHEMA mash;

CREATE TABLE mash.machines (
    group_id text NOT NULL CHECK (group_id <> ''),
    node_id text NOT NULL CHECK (node_id <> ''),
    instance text NOT NULL CHECK (instance <> ''),
    revision bigint NOT NULL DEFAULT 0 CHECK (revision >= 0),
    version text NOT NULL DEFAULT '',
    head jsonb,
    record_owner text NOT NULL CHECK (record_owner <> ''),
    PRIMARY KEY (group_id, node_id)
);

CREATE TABLE mash.chats (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL CHECK (id <> ''),
    provider text NOT NULL CHECK (provider IN ('claude-code','codex','opencode','copilot','cursor','antigravity')),
    title text,
    project text,
    repository text,
    created_at bigint,
    updated_at bigint,
    enrichment jsonb,
    subagent jsonb,
    ssh_copy boolean NOT NULL DEFAULT false,
    fingerprint text NOT NULL DEFAULT '',
    PRIMARY KEY (group_id, node_id, id),
    FOREIGN KEY (group_id, node_id) REFERENCES mash.machines ON DELETE CASCADE
);
CREATE INDEX chats_provider ON mash.chats(group_id, provider, node_id);
CREATE INDEX chats_project ON mash.chats(group_id, project, node_id);

CREATE TABLE mash.turns (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL CHECK (id <> ''),
    chat_id text NOT NULL,
    revision text NOT NULL,
    boundary text NOT NULL CHECK (boundary IN ('start','user_reply','branch','orphan')),
    closed boolean NOT NULL,
    created_at bigint,
    updated_at bigint,
    PRIMARY KEY (group_id, node_id, id),
    UNIQUE (group_id, node_id, chat_id, id),
    FOREIGN KEY (group_id, node_id, chat_id) REFERENCES mash.chats ON DELETE CASCADE
);

CREATE TABLE mash.messages (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL CHECK (id <> ''),
    chat_id text NOT NULL,
    ordinal bigint NOT NULL CHECK (ordinal >= 0),
    role text NOT NULL,
    context_parent text CHECK (context_parent IS NULL OR context_parent <> id),
    turn_id text,
    content text NOT NULL,
    projection text NOT NULL,
    created_at bigint,
    tools jsonb NOT NULL DEFAULT '{}',
    attachments jsonb NOT NULL DEFAULT '[]',
    PRIMARY KEY (group_id, node_id, id),
    UNIQUE (group_id, node_id, chat_id, ordinal),
    FOREIGN KEY (group_id, node_id, chat_id) REFERENCES mash.chats ON DELETE CASCADE,
    FOREIGN KEY (group_id, node_id, chat_id, turn_id) REFERENCES mash.turns(group_id,node_id,chat_id,id)
        DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX messages_time ON mash.messages(group_id, created_at, node_id) WHERE created_at IS NOT NULL;
CREATE INDEX messages_turn ON mash.messages(group_id, node_id, turn_id) WHERE turn_id IS NOT NULL;

CREATE TABLE mash.tombstones (
    group_id text NOT NULL,
    node_id text NOT NULL,
    provider text NOT NULL,
    chat_id text NOT NULL,
    forgotten_at bigint NOT NULL,
    PRIMARY KEY (group_id, node_id, provider, chat_id),
    FOREIGN KEY (group_id, node_id) REFERENCES mash.machines ON DELETE CASCADE
);

CREATE TABLE mash.ingestion_receipts (
    group_id text NOT NULL,
    node_id text NOT NULL,
    operation_id text NOT NULL CHECK (operation_id <> ''),
    request_digest text NOT NULL,
    revision bigint NOT NULL CHECK (revision >= 0),
    result jsonb NOT NULL,
    committed_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (group_id, node_id, operation_id),
    FOREIGN KEY (group_id, node_id) REFERENCES mash.machines ON DELETE CASCADE
);

CREATE TABLE mash.records (
    group_id text NOT NULL,
    node_id text NOT NULL,
    id text NOT NULL CHECK (id <> ''),
    owner text NOT NULL CHECK (owner <> ''),
    kind text NOT NULL CHECK (kind IN ('decision','preference','note')),
    scope text NOT NULL,
    revision bigint NOT NULL CHECK (revision > 0),
    forgotten boolean NOT NULL DEFAULT false,
    PRIMARY KEY (group_id,node_id,id),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines ON DELETE CASCADE
);
CREATE INDEX records_scope ON mash.records(group_id,node_id,owner,scope,kind);

CREATE TABLE mash.record_revisions (
    group_id text NOT NULL,
    node_id text NOT NULL,
    record_id text NOT NULL,
    revision bigint NOT NULL CHECK (revision > 0),
    body jsonb NOT NULL,
    recorded_at bigint NOT NULL,
    PRIMARY KEY (group_id,node_id,record_id,revision),
    FOREIGN KEY (group_id,node_id,record_id) REFERENCES mash.records ON DELETE CASCADE
);

CREATE TABLE mash.record_evidence (
    group_id text NOT NULL,
    node_id text NOT NULL,
    record_id text NOT NULL,
    revision bigint NOT NULL,
    position integer NOT NULL CHECK (position >= 0),
    chat_id text NOT NULL,
    message_id text NOT NULL,
    fingerprint text NOT NULL,
    quote text NOT NULL CHECK (quote <> ''),
    purpose text CHECK (purpose IN ('context','endorsement','report')),
    source_role text,
    PRIMARY KEY (group_id,node_id,record_id,revision,position),
    FOREIGN KEY (group_id,node_id,record_id,revision) REFERENCES mash.record_revisions ON DELETE CASCADE
);
CREATE INDEX record_evidence_chat ON mash.record_evidence(group_id,node_id,chat_id,record_id);

CREATE TABLE mash.record_links (
    group_id text NOT NULL,
    node_id text NOT NULL,
    source_id text NOT NULL,
    target_id text NOT NULL,
    relation text NOT NULL CHECK (relation IN ('supersedes','supports','contradicts')),
    CHECK (source_id <> target_id),
    PRIMARY KEY (group_id,node_id,source_id,target_id,relation),
    FOREIGN KEY (group_id,node_id,source_id) REFERENCES mash.records ON DELETE CASCADE,
    FOREIGN KEY (group_id,node_id,target_id) REFERENCES mash.records ON DELETE CASCADE
);
CREATE UNIQUE INDEX record_single_successor ON mash.record_links(group_id,node_id,target_id) WHERE relation='supersedes';

CREATE TABLE mash.record_confirmations (
    group_id text NOT NULL,
    node_id text NOT NULL,
    record_id text NOT NULL,
    revision bigint NOT NULL,
    message_id text NOT NULL,
    confirmed_at bigint NOT NULL,
    PRIMARY KEY (group_id,node_id,record_id,revision,message_id),
    FOREIGN KEY (group_id,node_id,record_id,revision) REFERENCES mash.record_revisions ON DELETE CASCADE
);

CREATE TABLE mash.record_operations (
    group_id text NOT NULL,
    node_id text NOT NULL,
    operation_id text NOT NULL,
    request_digest text NOT NULL,
    result jsonb NOT NULL,
    PRIMARY KEY (group_id,node_id,operation_id),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines ON DELETE CASCADE
);

CREATE TABLE mash.record_extractions (
    group_id text NOT NULL,
    node_id text NOT NULL,
    operation_id text NOT NULL,
    request_digest text NOT NULL,
    result jsonb NOT NULL,
    PRIMARY KEY (group_id,node_id,operation_id),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines ON DELETE CASCADE
);

CREATE TABLE mash.record_checkpoints (
    group_id text NOT NULL,
    node_id text NOT NULL,
    scope text NOT NULL,
    chat_id text NOT NULL,
    source_fingerprint text NOT NULL,
    PRIMARY KEY (group_id,node_id,scope,chat_id),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines ON DELETE CASCADE
);

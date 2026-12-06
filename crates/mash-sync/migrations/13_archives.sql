CREATE TABLE mash.archive_imports (
    group_id text NOT NULL,
    node_id text NOT NULL,
    operation_id text NOT NULL,
    request_digest text NOT NULL,
    result jsonb NOT NULL,
    PRIMARY KEY (group_id,node_id,operation_id),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines ON DELETE CASCADE
);

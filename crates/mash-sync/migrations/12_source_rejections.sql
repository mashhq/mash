CREATE TABLE mash.source_rejections (
    group_id text NOT NULL,
    node_id text NOT NULL,
    provider text NOT NULL,
    source_key text NOT NULL,
    modified_ns bigint NOT NULL,
    PRIMARY KEY (group_id,node_id,provider,source_key),
    FOREIGN KEY (group_id,node_id) REFERENCES mash.machines ON DELETE CASCADE
);

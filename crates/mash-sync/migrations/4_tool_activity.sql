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
    duration_ms numeric(20,0) CHECK (duration_ms >= 0 AND duration_ms <= 18446744073709551615),
    started_at bigint,
    completed_at bigint,
    duration_source text CHECK (duration_source IN ('provider','execution_boundaries')),
    duration_message_id text,
    pairing_status text NOT NULL CHECK (pairing_status IN ('paired','call_only','result_only','ambiguous')),
    duration_status text NOT NULL CHECK (duration_status IN ('measured','missing','ambiguous')),
    call_execution jsonb,
    result_execution jsonb,
    PRIMARY KEY (group_id,node_id,id),
    FOREIGN KEY (group_id,node_id,chat_id) REFERENCES mash.chats ON DELETE CASCADE,
    FOREIGN KEY (group_id,node_id,chat_id,turn_id) REFERENCES mash.turns(group_id,node_id,chat_id,id)
        DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX tool_activity_chat ON mash.tool_activity(group_id,node_id,chat_id);
CREATE INDEX tool_activity_time ON mash.tool_activity(group_id,started_at,node_id) WHERE started_at IS NOT NULL;

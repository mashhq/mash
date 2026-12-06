-- Drain admitted schema19 writers before publishing the new guard.
LOCK TABLE mash.machines IN EXCLUSIVE MODE;

-- Chat listing counts each chat's subagent chats. Without this index that count
-- reads every chat in the table once per listed chat. Most chats have no parent,
-- so the index holds only the chats that do.
CREATE INDEX chats_parent ON mash.chats(group_id,node_id,parent_chat_id)
    WHERE parent_chat_id IS NOT NULL;
ANALYZE mash.chats;

CREATE OR REPLACE FUNCTION mash.require_current_writer() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog AS $$
BEGIN
    IF current_setting('mash.writer_schema',true) IS DISTINCT FROM '20' THEN
        RAISE EXCEPTION 'history writer is superseded' USING ERRCODE='MSH01';
    END IF;
    RETURN NULL;
END
$$;

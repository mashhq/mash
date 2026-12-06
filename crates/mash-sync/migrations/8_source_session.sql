ALTER TABLE mash.chats ADD COLUMN source_session text;
CREATE INDEX chats_source_session ON mash.chats(group_id,node_id,source_session) WHERE source_session IS NOT NULL;

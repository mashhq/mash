-- A successfully parsed empty source still has a reusable acknowledged stamp.
ALTER TABLE mash.source_contributions ALTER COLUMN chat_id DROP NOT NULL;
ALTER TABLE mash.source_contributions ALTER COLUMN metadata DROP NOT NULL;
ALTER TABLE mash.source_contributions ADD CONSTRAINT contribution_metadata_presence
    CHECK ((chat_id IS NULL) = (metadata IS NULL));

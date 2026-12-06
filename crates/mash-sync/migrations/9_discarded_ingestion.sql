ALTER TABLE mash.ingestion_attempts ADD COLUMN chat_id text;
UPDATE mash.ingestion_attempts SET chat_id=metadata->>'id';
ALTER TABLE mash.ingestion_attempts ALTER COLUMN chat_id SET NOT NULL;
ALTER TABLE mash.ingestion_attempts ALTER COLUMN metadata DROP NOT NULL;
ALTER TABLE mash.ingestion_attempts ADD CHECK (metadata IS NULL OR metadata->>'id'=chat_id);

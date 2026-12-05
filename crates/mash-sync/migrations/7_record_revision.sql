ALTER TABLE mash.machines ADD COLUMN record_revision bigint NOT NULL DEFAULT 0 CHECK (record_revision >= 0);

-- Output-safe analytical fields are maintained by the canonical Rust writer.
-- Empty defaults fail closed for an existing row until its writer refreshes it.
ALTER TABLE mash.chats ADD COLUMN display_title text;
ALTER TABLE mash.chats ADD COLUMN display_project text;
ALTER TABLE mash.chats ADD COLUMN display_repository text;
ALTER TABLE mash.messages ADD COLUMN display_content text NOT NULL DEFAULT '';
ALTER TABLE mash.messages ADD COLUMN display_projection text NOT NULL DEFAULT '';
ALTER TABLE mash.messages ADD COLUMN display_tools jsonb NOT NULL DEFAULT '{}';
ALTER TABLE mash.messages ADD COLUMN display_attachments jsonb NOT NULL DEFAULT '[]';
ALTER TABLE mash.records ADD COLUMN display_scope text NOT NULL DEFAULT '';
ALTER TABLE mash.record_revisions ADD COLUMN display_body jsonb NOT NULL DEFAULT '{}';
ALTER TABLE mash.record_evidence ADD COLUMN display_quote text NOT NULL DEFAULT '';

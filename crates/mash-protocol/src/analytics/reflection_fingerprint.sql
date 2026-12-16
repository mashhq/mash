WITH dialogue AS (
    SELECT count(*) AS messages,
           CAST(coalesce(sum(hashtextextended(concat_ws(E'\x1f', source_id, chat_id, id, role,
               origin, ordinal, created_at, dialogue_characters, content_fingerprint), 0)), 0) AS TEXT)
               AS message_hash
    FROM messages WHERE has_dialogue
), talked AS (
    SELECT count(*) AS chats,
           CAST(coalesce(sum(hashtextextended(concat_ws(E'\x1f', source_id, id, agent,
               coalesce(title, ''), coalesce(project, ''), coalesce(repository, ''),
               coalesce(project_key, ''), coalesce(project_name, ''),
               coalesce(CAST(started_at AS TEXT), ''), is_subagent, started), 0)), 0) AS TEXT)
               AS chat_hash
    FROM chats
), machines AS (
    -- Which machine each source is, which the facts' machine shares read, and
    -- not its coverage: a machine reads partial while any of its scans is in
    -- flight, so a running index watcher flipped every period's fingerprint
    -- on each publication although its history was unchanged. The facts read
    -- no coverage, and whatever a publication changes in the period changes
    -- the messages or chats above.
    SELECT CAST(coalesce(sum(hashtextextended(concat_ws(E'\x1f', id, node), 0)), 0) AS TEXT)
               AS source_hash
    FROM sources
)
SELECT messages, message_hash, chats, chat_hash, source_hash FROM dialogue, talked, machines

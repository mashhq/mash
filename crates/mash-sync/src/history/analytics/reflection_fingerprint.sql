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
               coalesce(CAST(started_at AS TEXT), ''), is_subagent, started), 0)), 0) AS TEXT)
               AS chat_hash
    FROM chats
), machines AS (
    SELECT CAST(coalesce(sum(hashtextextended(concat_ws(E'\x1f', id, node, coverage), 0)), 0) AS TEXT)
               AS source_hash
    FROM sources
)
SELECT messages, message_hash, chats, chat_hash, source_hash FROM dialogue, talked, machines

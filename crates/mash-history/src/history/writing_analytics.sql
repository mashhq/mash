DELETE FROM mash.message_analytics a
WHERE a.group_id=$1 AND a.node_id=$2 AND a.chat_id=$3
  AND NOT EXISTS (
    SELECT 1 FROM mash.messages m
    WHERE m.group_id=a.group_id AND m.node_id=a.node_id AND m.id=a.id
      AND coalesce(m.created_at,0)=a.partition_key
      AND (m.chat_id,m.ordinal,m.role,m.context_parent,m.turn_id,m.created_at,
           m.content_fingerprint,m.analytical_nul,m.model_id,m.requested_model_id,
           m.dialogue_characters,m.has_dialogue,m.projection_present,m.origin)
          IS NOT DISTINCT FROM
          (a.chat_id,a.ordinal,a.role,a.context_parent,a.turn_id,a.created_at,
           a.content_fingerprint,a.analytical_nul,a.model_id,a.requested_model_id,
           a.dialogue_characters,a.has_dialogue,a.projection_present,a.origin));

-- Compare two chat-scoped sets. A generic anti-join plan can scan a
-- machine's analytics again for every message in a fresh chat.
INSERT INTO mash.message_analytics(
    group_id,node_id,id,chat_id,ordinal,role,context_parent,turn_id,created_at,
    content_fingerprint,analytical_nul,model_id,requested_model_id,
    dialogue_characters,has_dialogue,projection_present,origin,partition_key
)
SELECT group_id,node_id,id,chat_id,ordinal,role,context_parent,turn_id,created_at,
       content_fingerprint,analytical_nul,model_id,requested_model_id,
       dialogue_characters,has_dialogue,projection_present,origin,coalesce(created_at,0)
FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=$3
EXCEPT
SELECT group_id,node_id,id,chat_id,ordinal,role,context_parent,turn_id,created_at,
       content_fingerprint,analytical_nul,model_id,requested_model_id,
       dialogue_characters,has_dialogue,projection_present,origin,partition_key
FROM mash.message_analytics WHERE group_id=$1 AND node_id=$2 AND chat_id=$3

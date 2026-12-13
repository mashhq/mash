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

INSERT INTO mash.message_analytics(
    group_id,node_id,id,chat_id,ordinal,role,context_parent,turn_id,created_at,
    content_fingerprint,analytical_nul,model_id,requested_model_id,
    dialogue_characters,has_dialogue,projection_present,origin,partition_key
)
SELECT group_id,node_id,id,chat_id,ordinal,role,context_parent,turn_id,created_at,
       content_fingerprint,analytical_nul,model_id,requested_model_id,
       dialogue_characters,has_dialogue,projection_present,origin,coalesce(created_at,0)
FROM mash.messages m WHERE m.group_id=$1 AND m.node_id=$2 AND m.chat_id=$3
  AND NOT EXISTS (
    SELECT 1 FROM mash.message_analytics a
    WHERE a.group_id=m.group_id AND a.node_id=m.node_id AND a.chat_id=m.chat_id
      AND a.id=m.id AND a.partition_key=coalesce(m.created_at,0))

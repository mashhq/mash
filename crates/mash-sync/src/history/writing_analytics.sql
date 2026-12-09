INSERT INTO mash.message_analytics(
    group_id,node_id,id,chat_id,ordinal,role,context_parent,turn_id,created_at,
    content_fingerprint,analytical_nul,model_id,requested_model_id,
    dialogue_characters,has_dialogue,projection_present,origin,partition_key
)
SELECT group_id,node_id,id,chat_id,ordinal,role,context_parent,turn_id,created_at,
       content_fingerprint,analytical_nul,model_id,requested_model_id,
       dialogue_characters,has_dialogue,projection_present,origin,coalesce(created_at,0)
FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=$3

WITH message AS (
    INSERT INTO mash.messages(
        group_id,node_id,id,chat_id,ordinal,role,context_parent,created_at,
        content_fingerprint,analytical_nul,model_id,requested_model_id,
        dialogue_characters,has_dialogue,projection_present,origin,digest,input)
    VALUES($1,$2,$3,$4,$5,$6,$7,$10,$17,$18,
           $15::jsonb->'model'->>'observed',$15::jsonb->'model'->>'requested',
           char_length($14::text),btrim($14::text)<>'',octet_length($9::bytea)>0,$19,$20,$21)
    RETURNING group_id,node_id,id
)
INSERT INTO mash.message_payloads(
    group_id,node_id,id,content,projection,tools,attachments,
    display_content,display_projection,display_tools,display_attachments,source)
SELECT group_id,node_id,id,$8,$9,$11,$12,$13,$14,$15,$16,$22 FROM message

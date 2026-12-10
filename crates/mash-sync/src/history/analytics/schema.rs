use super::{Column, Schema, Table};

pub fn schema() -> Schema {
    let descriptions = [
        (
            "sources",
            "Machine revisions and ingestion coverage.",
            "id,node,revision,record_revision,schema_version,coverage",
        ),
        (
            "chats",
            "Conversations identified by source_id and id.",
            "source_id,id,agent,title,project,repository,started_at,updated_at,is_subagent,node,started,started_via",
        ),
        (
            "messages",
            "Canonical messages identified by source_id and id.",
            "source_id,id,chat_id,turn_id,ordinal,role,content,dialogue_text,created_at,model_id,requested_model_id,dialogue_characters,has_dialogue,node,origin,content_fingerprint",
        ),
        (
            "turns",
            "Conversation turns derived from canonical messages.",
            "source_id,id,chat_id,revision,boundary,closed,created_at,updated_at",
        ),
        (
            "tool_calls",
            "Tool invocations with measured durations and pairing evidence.",
            "source_id,id,chat_id,turn_id,call_id,tool_name,tool_kind,call_message_id,result_message_id,status,duration_ms,started_at,completed_at,duration_source,duration_message_id,pairing_status,duration_status",
        ),
        (
            "memories",
            "Current memory records with valid canonical evidence.",
            "source_id,id,kind,scope,revision,body,recorded_at",
        ),
        (
            "evidence",
            "Canonical passages supporting current memory revisions.",
            "source_id,record_id,revision,chat_id,message_id,quote",
        ),
    ];
    Schema {
        format_version: 1,
        tables: descriptions
            .into_iter()
            .map(|(name, description, fields)| Table {
                name: name.into(),
                description: description.into(),
                columns: fields
                    .split(',')
                    .map(|field| Column {
                        name: field.into(),
                        kind: match field {
                            "started_at" | "completed_at" | "updated_at" | "created_at"
                            | "recorded_at" => "TIMESTAMP WITH TIME ZONE",
                            "revision" | "ordinal" | "schema_version" | "dialogue_characters" => {
                                "BIGINT"
                            }
                            "duration_ms" => "NUMERIC",
                            "closed" | "is_subagent" | "has_dialogue" => "BOOLEAN",
                            _ => "TEXT",
                        }
                        .into(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

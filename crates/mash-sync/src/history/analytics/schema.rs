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
        (
            "usage",
            "The usage log: each search, view or list of history the service answered, by the machine that asked.",
            "source_id,id,occurred_at,operation,caller,client,client_version,mash_version,caller_session,query,parameters,outcome,error_kind,result_count,latency_ms,node",
        ),
        (
            "usage_results",
            "The chats, messages and memories each usage event named, in answer order; rank is null for one the request named.",
            "usage_source_id,usage_id,position,source_id,node,chat_id,message_id,record_id,rank,via",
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
                            | "recorded_at" | "occurred_at" => "TIMESTAMP WITH TIME ZONE",
                            // A usage event's id is a number; every other id is text.
                            "id" if name == "usage" => "BIGINT",
                            "revision"
                            | "ordinal"
                            | "schema_version"
                            | "dialogue_characters"
                            | "usage_id"
                            | "position"
                            | "rank"
                            | "result_count"
                            | "latency_ms" => "BIGINT",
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

use super::{FieldDefinition, FieldKind, Grain};
use crate::AppError;
use sea_query::{Cond, Condition, Expr, ExprTrait, Func};

const ALL: &[Grain] = &[
    Grain::Chats,
    Grain::Messages,
    Grain::Turns,
    Grain::ToolCalls,
    Grain::Sessions,
    Grain::Annotations,
    Grain::AnnotationFacts,
    Grain::ChatTopics,
    Grain::ChatSubjects,
];

#[expect(
    clippy::too_many_lines,
    reason = "the flat field catalogue keeps each field's type, grain, unit and meaning together"
)]
pub(super) fn definitions() -> Vec<FieldDefinition> {
    use FieldKind::{Boolean, Integer, Number, Text, Timestamp};
    use Grain::{Chats, Messages, Sessions, ToolCalls, Turns};
    let fields: &[(&str, FieldKind, &[Grain], &str, &str)] = &[
        (
            "dialogue_text",
            Text,
            &[Messages],
            "text",
            "Canonical dialogue text. Reading or matching it requires text materialization; dialogue_characters and has_dialogue avoid that cost for length and presence.",
        ),
        (
            "source_id",
            Text,
            ALL,
            "source",
            "Full canonical source identity.",
        ),
        (
            "chat_id",
            Text,
            ALL,
            "chat",
            "Chat identity qualified by source_id for grouping and distinct counts.",
        ),
        (
            "agent",
            Text,
            ALL,
            "agent",
            "Recorded parent conversation agent.",
        ),
        (
            "machine",
            Text,
            ALL,
            "machine",
            "Parent conversation machine ID.",
        ),
        (
            "project",
            Text,
            ALL,
            "project",
            "Nullable recorded project.",
        ),
        ("title", Text, ALL, "text", "Parent conversation title."),
        (
            "project_key",
            Text,
            ALL,
            "project",
            "Resolved project identity through current aliases.",
        ),
        (
            "project_name",
            Text,
            ALL,
            "text",
            "Resolved project display name; group with project_key because names need not be unique.",
        ),
        (
            "is_subagent",
            Boolean,
            ALL,
            "boolean",
            "Parent conversation subagent flag.",
        ),
        (
            "created_at",
            Timestamp,
            &[Messages, Turns],
            "instant",
            "Message or turn creation time. Undated rows are nullable.",
        ),
        (
            "started_at",
            Timestamp,
            &[Chats, ToolCalls, Sessions],
            "instant",
            "Chat start, tool start (the calling message's time where none was recorded) or session first event.",
        ),
        (
            "updated_at",
            Timestamp,
            &[Chats, Turns],
            "instant",
            "Recorded last update.",
        ),
        (
            "message_id",
            Text,
            &[Messages],
            "message",
            "Message identity qualified by source_id for distinct counts.",
        ),
        (
            "turn_id",
            Text,
            &[Messages, Turns, ToolCalls],
            "turn",
            "Turn identity qualified by source_id and chat_id.",
        ),
        ("role", Text, &[Messages], "role", "Recorded message role."),
        (
            "origin",
            Text,
            &[Messages],
            "origin",
            "Who put the message into the chat: person, or for user-role messages the agent wrote, harness, notification, agent, program or schedule.",
        ),
        (
            "has_dialogue",
            Boolean,
            &[Messages],
            "boolean",
            "Whether the message contains dialogue.",
        ),
        (
            "dialogue_characters",
            Integer,
            &[Messages],
            "characters",
            "Stored dialogue character count, avoiding text reads.",
        ),
        (
            "model",
            Text,
            &[Messages],
            "model",
            "Recorded model, with missing or empty IDs displayed as Unknown model.",
        ),
        (
            "model_id",
            Text,
            &[Messages],
            "model",
            "Nullable raw recorded model ID.",
        ),
        (
            "missing_model",
            Boolean,
            &[Messages],
            "boolean",
            "True when the recorded model ID is absent or empty.",
        ),
        (
            "requested_model_id",
            Text,
            &[Messages],
            "model",
            "Nullable requested model ID.",
        ),
        (
            "closed",
            Boolean,
            &[Turns],
            "boolean",
            "Recorded turn closed state.",
        ),
        (
            "duration_seconds",
            Number,
            &[Turns],
            "seconds",
            "Valid recorded turn span, including possible idle time. Invalid spans are NULL.",
        ),
        (
            "tool_id",
            Text,
            &[ToolCalls],
            "tool call",
            "Tool activity identity qualified by source_id.",
        ),
        (
            "tool_name",
            Text,
            &[ToolCalls],
            "tool",
            "Recorded name with missing names displayed as Unknown tool.",
        ),
        (
            "tool_kind",
            Text,
            &[ToolCalls],
            "tool kind",
            "Recorded tool kind.",
        ),
        (
            "status",
            Text,
            &[ToolCalls],
            "status",
            "Recorded tool status.",
        ),
        (
            "duration_status",
            Text,
            &[ToolCalls],
            "status",
            "Measured, derived, missing or ambiguous duration coverage.",
        ),
        (
            "pairing_status",
            Text,
            &[ToolCalls],
            "status",
            "Tool call/result pairing coverage.",
        ),
        (
            "duration_ms",
            Number,
            &[ToolCalls],
            "milliseconds",
            "Measured unambiguous tool duration. Other rows are NULL.",
        ),
        (
            "derived_duration_ms",
            Number,
            &[ToolCalls],
            "milliseconds",
            "Tool duration estimated from the call and result message times where none was recorded. Other rows are NULL.",
        ),
        (
            "program",
            Text,
            &[ToolCalls],
            "program",
            "What a shell call ran: the first word of its command once wrappers such as cd, env, timeout and bash -c are taken away. Unclassified when the command could not be read literally; null for tools other than a shell.",
        ),
        (
            "program_status",
            Text,
            &[ToolCalls],
            "status",
            "named or unclassified for a shell call; null for other tools.",
        ),
        (
            "exit_status",
            Integer,
            &[ToolCalls],
            "exit code",
            "The exit code a shell call's result recorded; null where none was recorded.",
        ),
        (
            "completed_at",
            Timestamp,
            &[ToolCalls],
            "instant",
            "Tool completion time: recorded, or the result message's time for a derived duration.",
        ),
        (
            "session_number",
            Integer,
            &[Sessions],
            "session",
            "Session number within source and chat: stored sessions count from the chat's first; another idle time counts within the selection.",
        ),
        (
            "ended_at",
            Timestamp,
            &[Sessions],
            "instant",
            "Session last event.",
        ),
        (
            "elapsed_minutes",
            Number,
            &[Sessions],
            "minutes",
            "Elapsed first-to-last event span (active time), including zero.",
        ),
        (
            "message_count",
            Integer,
            &[Sessions],
            "messages",
            "All dated canonical messages in the session.",
        ),
        (
            "busy_minutes",
            Number,
            &[Sessions],
            "minutes",
            "Time within the session when a tool call was running, overlaps merged. Stored sessions only; null at another idle time.",
        ),
        (
            "session_turns",
            Integer,
            &[Sessions],
            "turns",
            "Turns with a message in the session. Stored sessions only.",
        ),
        (
            "session_tool_calls",
            Integer,
            &[Sessions],
            "calls",
            "Tool calls whose calling message is in the session. Stored sessions only.",
        ),
    ];
    fields
        .iter()
        .chain(super::annotation_fields::FIELDS)
        .chain(super::topic_fields::FIELDS)
        .map(|(name, kind, grains, unit, description)| FieldDefinition {
            name: (*name).into(),
            kind: *kind,
            grains: grains.to_vec(),
            unit: (*unit).into(),
            description: (*description).into(),
        })
        .collect()
}

pub(super) fn definition(name: &str, grain: Grain) -> Result<FieldDefinition, AppError> {
    definitions()
        .into_iter()
        .find(|field| field.name == name && field.grains.contains(&grain))
        .ok_or_else(|| {
            AppError::usage(format!(
                "field {name:?} is unavailable at {} grain; available fields: {}",
                grain.name(),
                definitions()
                    .into_iter()
                    .filter(|field| field.grains.contains(&grain))
                    .map(|field| field.name)
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })
}

pub(super) fn expression(name: &str, grain: Grain) -> Result<Expr, AppError> {
    definition(name, grain)?;
    let expr = match name {
        "agent" | "project" | "project_key" | "project_name" | "title" | "is_subagent" => {
            Expr::col(("c", name.to_owned()))
        }
        "machine" => Expr::col(("c", "node")),
        "topic" => Func::coalesce([Expr::col(("r", "title")), Expr::val("Unnamed topic")]).into(),
        "topic_level" => Expr::col(("r", "level")),
        "topic_top" => Expr::col(("r", "top")),
        "parent_topic_id" => Expr::col(("r", "parent_id")),
        "topic_phrases" => Expr::col(("r", "phrases")),
        "subject" if grain == Grain::ChatSubjects => {
            Func::coalesce([Expr::col(("r", "subject")), Expr::val("Unnamed subject")]).into()
        }
        "subject_mentions" => Expr::col(("r", "mentions")),
        "subject_variants" => Expr::col(("r", "variants")),
        "chat_id" if grain == Grain::Chats => Expr::col(("r", "id")),
        "message_id" | "tool_id" => Expr::col(("r", "id")),
        "turn_id" if grain == Grain::Turns => Expr::col(("r", "id")),
        "model" => Func::coalesce([missing_model_id(), Expr::val("Unknown model")]).into(),
        "missing_model" => missing_model_id().is_null(),
        "tool_name" => {
            Func::coalesce([Expr::col(("r", "tool_name")), Expr::val("Unknown tool")]).into()
        }
        "duration_seconds" => Expr::case(
            valid_turn(),
            epoch(Expr::col(("r", "updated_at")).sub(Expr::col(("r", "created_at")))),
        )
        .finally(Expr::cust("NULL"))
        .into(),
        "duration_ms" => Expr::case(measured_tool(), Expr::col(("r", "duration_ms")))
            .finally(Expr::cust("NULL"))
            .into(),
        "program" => Expr::case(
            Expr::col(("r", "program_status")).eq("unclassified"),
            Expr::val("Unclassified"),
        )
        .finally(Expr::col(("r", "program")))
        .into(),
        "derived_duration_ms" => Expr::case(
            Expr::col(("r", "duration_status")).eq("derived"),
            Expr::col(("r", "duration_ms")),
        )
        .finally(Expr::cust("NULL"))
        .into(),
        _ => Expr::col(("r", name.to_owned())),
    };
    Ok(expr)
}

pub(super) fn missing_model_id() -> Expr {
    Func::cust("nullif")
        .args([Expr::col(("r", "model_id")), Expr::val("")])
        .into()
}

pub(super) fn valid_turn() -> Condition {
    Cond::all()
        .add(Expr::col(("r", "created_at")).is_not_null())
        .add(Expr::col(("r", "updated_at")).gte(Expr::col(("r", "created_at"))))
}

pub(super) fn measured_tool() -> Condition {
    Cond::all()
        .add(Expr::col(("r", "duration_status")).eq("measured"))
        .add(Expr::col(("r", "duration_ms")).is_not_null())
}

pub(super) fn epoch(expression: Expr) -> Expr {
    Expr::cust_with_expr("extract(epoch FROM $1)", expression)
}

pub(super) fn chat_join(grain: Grain) -> Condition {
    Cond::all()
        .add(Expr::col(("c", "source_id")).equals(("r", "source_id")))
        .add(Expr::col(("c", "id")).equals((
            "r",
            if grain == Grain::Chats {
                "id"
            } else {
                "chat_id"
            },
        )))
}

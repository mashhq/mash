"""The analytical contract is independent of history's physical tables."""

from .models import (
    Chat,
    Column,
    Evidence,
    Memory,
    Message,
    Record,
    Source,
    ToolCall,
    Turn,
)

TABLES: dict[str, tuple[type[Record], str]] = {
    "sources": (Source, "Dataset source revisions and known coverage."),
    "chats": (Chat, "One conversation per source_id and id."),
    "messages": (
        Message,
        "Canonical messages. Join chats using source_id and chat_id.",
    ),
    "turns": (Turn, "Derived conversation turns, scoped to source_id."),
    "tool_calls": (
        ToolCall,
        "Canonical tool activity with source-qualified pairs and execution evidence.",
    ),
    "memories": (Memory, "Current, non-forgotten memory records."),
    "evidence": (Evidence, "Valid canonical evidence supporting memory revisions."),
}
TIMESTAMPS = {"started_at", "completed_at", "updated_at", "created_at", "recorded_at"}
INTEGERS = {"revision", "ordinal", "schema_version"}


class Table(Record):
    name: str
    description: str
    columns: list[Column]


class Schema(Record):
    format_version: int = 1
    tables: list[Table]


def describe_schema() -> Schema:
    tables = []
    for name, (model, description) in TABLES.items():
        columns = []
        for field in model.model_fields:
            if name == "tool_calls" and field in {"call_execution", "result_execution"}:
                continue  # Endpoint records support rescoping the flat logical view.
            sql_type = "VARCHAR"
            if field in TIMESTAMPS:
                sql_type = "TIMESTAMP WITH TIME ZONE"
            elif field in INTEGERS:
                sql_type = "BIGINT"
            elif field == "duration_ms":
                sql_type = "NUMERIC"
            elif field in {"closed", "is_subagent"}:
                sql_type = "BOOLEAN"
            columns.append(Column(name=field, type=sql_type))
        if name == "messages":
            columns.extend(
                [
                    Column(name="dialogue_characters", type="BIGINT"),
                    Column(name="has_dialogue", type="BOOLEAN"),
                ]
            )
        if name in {"chats", "messages"}:
            columns.append(Column(name="node", type="TEXT"))
        if name == "messages":
            # Changes exactly when the message's stored content does.
            columns.append(Column(name="content_fingerprint", type="TEXT"))
        tables.append(Table(name=name, description=description, columns=columns))
    return Schema(tables=tables)

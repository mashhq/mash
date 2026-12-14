"""Translate recorded dialogue and tool activity without guessing source facts."""

from collections.abc import Iterable
from typing import Literal

from mash import exporter
from pydantic import JsonValue, TypeAdapter, ValidationError

from .source import Origin, Row, Session, SourceError, SourceModel


class Function(SourceModel):
    name: str
    arguments: JsonValue


class Invocation(SourceModel):
    id: str
    type: Literal["function"]
    function: Function


CALLS = TypeAdapter(list[Invocation])
JSON = TypeAdapter(JsonValue)


def milliseconds(seconds: float) -> int:
    return int(seconds * 1000)


def chat_origin(
    session: Session, origin: Origin | None, parents: dict[str, Session]
) -> exporter.ChatOrigin:
    continued_from = None
    parent = parents.get(session.parent_session_id or "")
    # Hermes also uses parent_session_id for branches and delegate agents.
    # Its own get_compression_tip applies these two tests to continuations.
    if (
        parent is not None
        and parent.end_reason == "compression"
        and parent.ended_at is not None
        and session.started_at >= parent.ended_at
    ):
        continued_from = parent.id
    conversation: Literal["direct", "group", "channel", "thread"] | None = None
    if origin is not None:
        conversation = "direct" if origin.chat_type == "dm" else origin.chat_type
    return exporter.ChatOrigin(
        platform=origin.platform if origin else session.source,
        conversation=conversation,
        workspace_id=origin.guild_id if origin else None,
        channel_id=(origin.parent_chat_id or origin.chat_id) if origin else None,
        thread_id=origin.thread_id if origin else None,
        continued_from=continued_from,
    )


def events(
    row: Row,
) -> list[exporter.Message | exporter.ToolCall | exporter.ToolResult]:
    if row.role == "session_meta":
        return []
    text = row.content or ""
    if text.startswith("\0json:"):
        raise SourceError(
            "structured message content needs an explicit multimodal conversion"
        )
    at = milliseconds(row.timestamp)
    if row.role == "tool":
        if not row.tool_call_id or row.tool_calls:
            raise SourceError(
                "tool result has no call identity or also contains invocations"
            )
        return [
            exporter.ToolResult(
                id=f"row:{row.id}", call_id=row.tool_call_id, text=text, at=at
            )
        ]
    if row.tool_call_id:
        raise SourceError("non-tool message contains a result identity")
    result: list[exporter.Message | exporter.ToolCall | exporter.ToolResult] = []
    if text or not row.tool_calls:
        result.append(
            exporter.Message(
                id=f"row:{row.id}",
                role=row.role,
                text=text,
                at=at,
                source_message_id=row.platform_message_id,
            )
        )
    if not row.tool_calls:
        return result
    if row.role != "assistant":
        raise SourceError("only assistant messages may contain tool invocations")
    try:
        calls = CALLS.validate_json(row.tool_calls)
    except ValidationError as error:
        raise SourceError("unsupported tool invocation") from error
    for call in calls:
        arguments = call.function.arguments
        if isinstance(arguments, str):
            try:
                arguments = JSON.validate_json(arguments)
            except ValidationError:
                # The agent may have persisted malformed arguments; retain
                # that actual string rather than manufacturing an object.
                pass
        result.append(
            exporter.ToolCall(
                id=call.id, name=call.function.name, arguments=arguments, at=at
            )
        )
    return result


def convert(
    session: Session,
    rows: Iterable[Row],
    origin: Origin | None,
    parents: dict[str, Session],
) -> tuple[exporter.Chat, int]:
    chat = exporter.Chat(
        id=session.id,
        title=session.title,
        project=session.cwd,
        started_at=milliseconds(session.started_at),
        origin=chat_origin(session, origin, parents),
    )
    if session.system_prompt:
        # This is recorded session context, not a timestamped message or a
        # reason to attribute the session's user/model to every later row.
        chat.add(
            exporter.Message(
                id="session:system-prompt", role="system", text=session.system_prompt
            )
        )
    skipped = 0
    latest = session.started_at
    for row in rows:
        latest = max(latest, row.timestamp)
        if row.role == "session_meta":
            skipped += 1
        for event in events(row):
            chat.add(event)
    chat.updated_at = milliseconds(max(latest, session.ended_at or latest))
    return chat, skipped

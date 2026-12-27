"""Codex extract layer split from codex for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

from typing import Any

from blake3 import blake3

from mash.connector import (
    Attachment,
    Role,
    ToolCallActivity,
    ToolResultActivity,
)
from mash.connectors.common import (
    parse_rfc3339_ms,
)

from .codex_content import (
    _ABSENT,
    _attachment_from_path,
    _attachment_from_url,
    _content_attachments,
    _content_tools,
    _decode_content,
    _HardError,
    _kind,
    _opt_str,
    _projected_content,
    _RecordError,
    _stringify,
)

MAX_FILES = 32

MAX_TOOL_OUTPUT_CHARS = 128 * 1024

_ROLES = {"user", "assistant", "system", "developer", "tool"}


class _CompletedItem:
    def __init__(self, raw: object) -> None:
        record = raw if isinstance(raw, dict) else None
        if record is None:
            raise _RecordError("completed item is not an object")
        kind = record.get("type")
        if not isinstance(kind, str):
            raise _RecordError("completed item has no type")
        self.kind = kind
        self.id: str | None = None
        self.texts: list[str] = []
        self.attachments = 0
        self.attachment_refs: list[Attachment] = []
        if kind == "UserMessage":
            self.id = _req_str(record, "id")
            content = record.get("content")
            if not isinstance(content, list):
                raise _RecordError("completed item content is not a list")
            markers = 0
            for item in content:
                item_record = item if isinstance(item, dict) else None
                if item_record is None:
                    raise _RecordError("user content item is not an object")
                item_kind = item_record.get("type")
                if not isinstance(item_kind, str):
                    raise _RecordError("user content item has no type")
                if item_kind == "text":
                    self.texts.append(_req_str(item_record, "text"))
                elif item_kind == "image":
                    image_url = _opt_str(item_record, "image_url")
                    if len(self.attachment_refs) < MAX_FILES:
                        self.attachment_refs.append(
                            _attachment_from_url("image", image_url)
                            if image_url is not None
                            else Attachment.external(
                                name="image",
                                media_type="application/octet-stream",
                            )
                        )
                    markers += 1
                elif item_kind == "local_image":
                    path = _req_str(item_record, "path")
                    if len(self.attachment_refs) < MAX_FILES:
                        self.attachment_refs.append(_attachment_from_path(path))
                    markers += 1
            self.attachments = min(markers, MAX_FILES)
        elif kind == "AgentMessage":
            self.id = _req_str(record, "id")
            content = record.get("content")
            if not isinstance(content, list):
                raise _RecordError("completed item content is not a list")
            for item in content:
                item_record = item if isinstance(item, dict) else None
                if item_record is None:
                    raise _RecordError("agent content item is not an object")
                item_kind = item_record.get("type")
                if not isinstance(item_kind, str):
                    raise _RecordError("agent content item has no type")
                if item_kind == "Text":
                    self.texts.append(_req_str(item_record, "text"))


def _req_str(record: dict[str, Any], key: str) -> str:
    value = record.get(key)
    if not isinstance(value, str):
        raise _RecordError(f"field {key} is not a string")
    return value


class _Payload:
    def __init__(self, raw: object) -> None:
        record = raw if isinstance(raw, dict) else None
        if record is None:
            raise _RecordError("payload is not an object")
        self.kind = _kind(record.get("type"))
        self.model = _opt_str(record, "model")
        self.id = _opt_str(record, "id")
        self.session_id = _opt_str(record, "session_id")
        self.call_id = _opt_str(record, "call_id")
        self.turn_id = _opt_str(record, "turn_id")
        self.thread_id = _opt_str(record, "thread_id")
        self.name = _opt_str(record, "name")
        role = record.get("role")
        if role is not None and not isinstance(role, str):
            raise _RecordError("payload role is not a string")
        self.role = role
        content = record.get("content")
        self.content = _decode_content(content) if content is not None else None
        self.arguments = record.get("arguments", _ABSENT)
        self.input = record.get("input", _ABSENT)
        self.output = record.get("output", _ABSENT)
        item = record.get("item")
        self.item = _CompletedItem(item) if item is not None else None
        self.cwd = _opt_str(record, "cwd")
        self.repository_url = _metadata_repository(record)


def _metadata_repository(record: dict[str, Any]) -> str | None:
    git = record.get("git")
    if git is None:
        return None
    if not isinstance(git, dict):
        raise _RecordError("git metadata is not an object")
    return _opt_str(git, "repository_url")


class _Record:
    def __init__(self, raw: object) -> None:
        record = raw if isinstance(raw, dict) else None
        if record is None:
            raise _RecordError("record is not an object")
        self.kind = _kind(record.get("type"))
        self.timestamp = _opt_str(record, "timestamp")
        payload = record.get("payload")
        self.payload = _Payload(payload) if payload is not None else None
        message = record.get("message")
        if message is not None:
            _Payload(message)
        self.cwd = _opt_str(record, "cwd")
        self.repository_url = _metadata_repository(record)


class _Extracted:
    def __init__(
        self,
        *,
        role: Role,
        content: str,
        dialogue_text: str | None,
        source_id: str | None,
        created_at: int | None,
        session_id: str | None = None,
        tool_calls: list[ToolCallActivity] | None = None,
        tool_results: list[ToolResultActivity] | None = None,
        attachments: list[Attachment] | None = None,
        model_requested: str | None = None,
    ) -> None:
        self.role = role
        self.content = content
        self.dialogue_text = dialogue_text
        self.source_id = source_id
        self.created_at = created_at
        self.session_id = session_id
        self.tool_calls = tool_calls or []
        self.tool_results = tool_results or []
        self.attachments = attachments or []
        self.model_requested = model_requested


def _model_identity(value: str | None) -> str | None:
    if value is None or value == "<synthetic>":
        return None
    if not value.strip() or len(value.encode("utf-8")) > 4096:
        return None
    if any(ord(char) < 0x20 or ord(char) == 0x7F for char in value):
        return None
    return value


def _extract_response_item(record: _Record) -> _Extracted | None:
    payload = record.payload
    assert payload is not None
    created_at = parse_rfc3339_ms(record.timestamp)
    if payload.kind == "message":
        if payload.content is None:
            return None
        projected = _projected_content(payload.content)
        if projected is None:
            return None
        content, projection = projected
        role = payload.role if payload.role is not None else "assistant"
        if role not in _ROLES:
            raise _HardError(f"Codex payload role is not portable: {role}")
        calls, results = _content_tools(payload.content)
        return _Extracted(
            role=role,  # type: ignore[arg-type]
            content=content,
            dialogue_text=projection,
            source_id=payload.id
            or (f"message:{payload.call_id}" if payload.call_id is not None else None),
            created_at=created_at,
            tool_calls=calls,
            tool_results=results,
            attachments=_content_attachments(payload.content),
        )
    if payload.kind in ("function_call", "custom_tool_call"):
        value = payload.arguments if payload.arguments is not _ABSENT else payload.input
        name = payload.name or "unknown"
        rendered = "" if value is _ABSENT else _stringify(value)
        return _Extracted(
            role="assistant",
            content=f"Tool {name}: {rendered}",
            dialogue_text="",
            source_id=payload.id
            or (
                f"{payload.kind}:{payload.call_id}"
                if payload.call_id is not None
                else None
            ),
            created_at=created_at,
            tool_calls=[
                ToolCallActivity(
                    name=payload.name,
                    call_id=payload.call_id,
                    input=None if value is _ABSENT else value,
                )
            ],
        )
    if payload.kind in ("function_call_output", "custom_tool_call_output"):
        if payload.output is _ABSENT:
            return None
        rendered = _stringify(payload.output)
        return _Extracted(
            role="tool",
            content=rendered[:MAX_TOOL_OUTPUT_CHARS],
            dialogue_text="",
            source_id=payload.id
            or (
                f"{payload.kind}:{payload.call_id}"
                if payload.call_id is not None
                else None
            ),
            created_at=created_at,
            tool_results=[ToolResultActivity(call_id=payload.call_id, is_error=None)],
        )
    return None


def _extract_completed(record: _Record) -> _Extracted | None:
    payload = record.payload
    assert payload is not None
    item = payload.item
    if item is None or item.kind not in ("UserMessage", "AgentMessage"):
        return None
    turn = payload.turn_id
    if turn is None:
        return None
    projection = "\n".join(item.texts)
    if item.kind == "UserMessage" and item.attachments:
        dialogue_text: str | None = projection
        pieces = [projection] if projection else []
        pieces.extend(["[Attachment: image]"] * item.attachments)
        content = "\n".join(pieces)
        role = "user"
    else:
        dialogue_text = None
        content = projection
        role = "user" if item.kind == "UserMessage" else "assistant"
    return _Extracted(
        role=role,
        content=content,
        dialogue_text=dialogue_text,
        source_id=f"completed:{turn}:{item.id}",
        created_at=parse_rfc3339_ms(record.timestamp),
        session_id=payload.thread_id,
        attachments=item.attachment_refs,
    )


class _Candidate:
    def __init__(
        self,
        *,
        origin: str,
        role: str,
        digest: bytes,
        turn: str | None,
        next_turn: bool,
    ) -> None:
        self.origin = origin
        self.role = role
        self.digest = digest
        self.turn = turn
        self.next_turn = next_turn


class _Extractor:
    def __init__(self) -> None:
        self.requested_model: str | None = None
        self.model_turn: str | None = None
        self.turn: str | None = None
        self.completed_user = False
        self.pending: _Candidate | None = None

    def next(self, record: _Record) -> _Extracted | None:
        payload = record.payload
        if payload is None:
            return None
        if record.kind == "turn_context":
            self.model_turn = payload.turn_id
            self.requested_model = _model_identity(payload.model)
            return None
        if record.kind == "session_meta":
            self.requested_model = None
            self.model_turn = None
        if record.kind == "event_msg":
            if payload.kind == "task_started":
                turn = payload.turn_id
                if turn is None:
                    return None
                previous = self.model_turn if self.model_turn is not None else self.turn
                if previous is not None and previous != turn:
                    self.requested_model = None
                    self.model_turn = None
                if self.pending is not None:
                    if self.pending.next_turn:
                        self.pending.turn = turn
                        self.pending.next_turn = False
                    elif self.pending.turn != turn:
                        self.pending = None
                self.turn = turn
                self.completed_user = False
                return None
            if payload.kind == "task_complete":
                if self.turn != payload.turn_id:
                    return None
                if self.pending is not None and not self.pending.next_turn:
                    self.pending = None
                self.turn = None
                self.requested_model = None
                self.model_turn = None
                self.completed_user = False
                return None
        if record.kind == "response_item":
            origin = "raw"
            message = _extract_response_item(record)
            if message is None:
                return None
        elif record.kind == "event_msg" and payload.kind == "item_completed":
            origin = "completed"
            message = _extract_completed(record)
            if message is None:
                return None
        else:
            return None
        if message.role == "assistant":
            message.model_requested = self.requested_model
        if (
            not message.content.strip()
            or message.role not in ("user", "assistant")
            or message.dialogue_text == ""
        ):
            return message
        turn = payload.turn_id if origin == "completed" else self.turn
        next_turn = (
            origin == "raw"
            and message.role == "user"
            and (self.turn is None or self.completed_user)
        )
        digest = blake3(message.content.encode("utf-8")).digest()
        counterpart = (
            self.pending is not None
            and self.pending.origin != origin
            and self.pending.role == message.role
            and self.pending.digest == digest
            and (
                self.pending.turn == turn
                or (self.pending.next_turn and origin == "completed")
            )
        )
        if origin == "completed" and message.role == "user":
            self.completed_user = True
        if counterpart:
            self.pending = None
            return None
        self.pending = _Candidate(
            origin=origin,
            role=message.role,
            digest=digest,
            turn=turn,
            next_turn=next_turn,
        )
        return message

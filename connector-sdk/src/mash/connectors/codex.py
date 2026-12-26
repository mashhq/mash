"""Codex rollout reader: `rollout-*.jsonl` session histories.

A faithful port of the Rust reader in `crates/mash-ingest/src/parsers.rs`
(the `Fold` pass), `parsers/fold.rs`, `parsers/codex.rs` (the raw/completed
counterpart reconciliation), `json.rs` (the record model and content
projection) and `records/codex.rs` (the oversized lifecycle-line skip).
One file is one session; the session identity comes from its first
`session_meta`. Raw `response_item` records and completed `event_msg`
items describe the same dialogue twice, so the extractor reconciles
nearest counterparts by content digest and emits each utterance once.

Two named approximations: a payload role outside the SDK's five literals
(Rust `Role::Other`) fails the read, as the SDK cannot carry it; and
attachment objects are not materialised — their `[Attachment: …]`
markers are part of the message content, exactly as the Rust reader
renders them, and the parity record does not compare attachment lists.
"""

from __future__ import annotations

import json
import subprocess
from collections.abc import Iterator
from pathlib import Path
from typing import Any

from blake3 import blake3

from mash.connector import (
    Chat,
    Message,
    ReadDiagnostics,
    Role,
    Source,
    ToolCall,
    ToolCallActivity,
    ToolResult,
    ToolResultActivity,
    serve,
)
from mash.connector.foundation import (
    SourceProblem,
    connector_source_key,
    stable_id,
    walk_roots,
)
from mash.connectors import dialogue
from mash.connectors.common import (
    MAX_RECORD_BYTES,
    Located,
    compact_json,
    complete_json_lines,
    discover_from,
    parse_rfc3339_ms,
    read_stable,
    serde_json_error,
    stamp_plain_file,
)
from mash.connectors.registry import register

PROVIDER = "codex"
MAX_TOOL_OUTPUT_CHARS = 128 * 1024
MAX_FILES = 32
_ABSENT: Any = object()

_KINDS = {
    "user": "user",
    "assistant": "assistant",
    "system": "system",
    "text": "text",
    "response_item": "response_item",
    "event_msg": "event_msg",
    "item_completed": "item_completed",
    "task_started": "task_started",
    "task_complete": "task_complete",
    "session_meta": "session_meta",
    "turn_context": "turn_context",
    "message": "message",
    "function_call": "function_call",
    "custom_tool_call": "custom_tool_call",
    "function_call_output": "function_call_output",
    "custom_tool_call_output": "custom_tool_call_output",
    "thinking": "thinking",
    "toolCall": "toolCall",
    "tool_use": "tool_use",
    "tool_result": "tool_result",
    "input_text": "input_text",
    "output_text": "output_text",
    "image": "image",
    "input_image": "input_image",
    "document": "document",
    "attachment": "attachment",
}

_CONTEXT_KINDS = {
    "tool_use",
    "image",
    "input_image",
    "document",
    "toolCall",
    "tool_result",
    "thinking",
    "event_msg",
    "item_completed",
    "task_started",
    "task_complete",
    "attachment",
    "unknown",
    "system",
}

_ROLES = {"user", "assistant", "system", "developer", "tool"}


class _HardError(Exception):
    """A parse failure the Rust reader reports as `failed/read_failed`."""


class _RecordError(Exception):
    """A line the Rust `Record` decode rejects (counted, not fatal)."""


def _accept(path: Path, explicit: bool) -> bool:
    return path.suffix.lower() == ".jsonl"


def _enumerate(roots: tuple[Path, ...]) -> Iterator[Located | SourceProblem]:
    for item in walk_roots(roots, _accept):
        if isinstance(item, SourceProblem):
            yield item
            continue
        stamp = stamp_plain_file(item)
        yield Located(
            source=stamp.source(connector_source_key(item)),
            path=item,
            stamp=stamp,
        )


def discover(roots: tuple[Path, ...]) -> tuple[list[Source], bool]:
    return discover_from(_enumerate, roots)


def read(
    roots: tuple[Path, ...], source: Source
) -> tuple[Source, Chat | None, ReadDiagnostics]:
    return read_stable(_enumerate, _parse, roots, source)


def main() -> None:
    serve(discover, read, read_batch=True, read_current=True)


# ---------------------------------------------------------------------------
# The record model (json.rs), decoded strictly where the Rust types are


def _kind(value: object) -> str:
    if value is None:
        return "unknown"
    if not isinstance(value, str):
        raise _RecordError("record kind is not a string")
    return _KINDS.get(value, "unknown")


def _opt_str(record: dict[str, Any], key: str) -> str | None:
    value = record.get(key)
    if value is None:
        return None
    if not isinstance(value, str):
        raise _RecordError(f"field {key} is not a string")
    return value


def _stringify(value: Any) -> str:
    """json::stringify: a string value renders as itself, else compact JSON."""

    if isinstance(value, str):
        return value
    return compact_json(value)


class _Block:
    def __init__(self, raw: object) -> None:
        record = raw if isinstance(raw, dict) else None
        if record is None:
            raise _RecordError("content block is not an object")
        self.kind = _kind(record.get("type"))
        self.text = _opt_str(record, "text")
        content = record.get("content")
        self.content = _decode_content(content) if content is not None else None
        self.thinking = _opt_str(record, "thinking")
        self.name = _opt_str(record, "name")
        self.id = _opt_str(record, "id")
        self.tool_use_id = _opt_str(record, "tool_use_id")
        is_error = record.get("is_error")
        if is_error is not None and type(is_error) is not bool:
            raise _RecordError("block is_error is not a boolean")
        self.is_error = is_error
        self.arguments = record.get("arguments", _ABSENT)
        self.input = record.get("input", _ABSENT)
        self.title = _opt_str(record, "title")
        self.image_url = _opt_str(record, "image_url")
        source = record.get("source")
        if source is not None:
            _decode_media_source(source)

    def flatten(self) -> str | None:
        text = self.text
        if text is None and self.content is not None and self.content[0] == "text":
            text = self.content[1]
        if text is not None:
            return text
        if self.kind in ("image", "input_image", "document"):
            name = self.title or ("document" if self.kind == "document" else "image")
            return f"[Attachment: {name}]"
        if self.kind == "thinking":
            if self.thinking is None:
                return None
            return f"[Thinking] {self.thinking}"
        if self.kind in ("toolCall", "tool_use"):
            value = self.arguments if self.kind == "toolCall" else self.input
            rendered = "" if value is _ABSENT else _stringify(value)
            return f"Tool {self.name or 'unknown'}: {rendered}"
        if self.kind == "tool_result":
            if self.content is None:
                return None
            return _flatten_content(self.content)
        return None

    def tools(self) -> tuple[list[ToolCallActivity], list[ToolResultActivity]]:
        if self.kind == "tool_use":
            return (
                [
                    ToolCallActivity(
                        name=self.name,
                        call_id=self.id,
                        input=None if self.input is _ABSENT else self.input,
                    )
                ],
                [],
            )
        if self.kind == "toolCall":
            return (
                [
                    ToolCallActivity(
                        name=self.name,
                        call_id=self.id,
                        input=None if self.arguments is _ABSENT else self.arguments,
                    )
                ],
                [],
            )
        if self.kind == "tool_result":
            return (
                [],
                [ToolResultActivity(call_id=self.tool_use_id, is_error=self.is_error)],
            )
        return [], []


def _decode_media_source(raw: object) -> None:
    record = raw if isinstance(raw, dict) else None
    if record is None:
        raise _RecordError("media source is not an object")
    kind = record.get("type")
    if not isinstance(kind, str):
        raise _RecordError("media source has no type")
    if kind == "base64":
        _opt_str(record, "media_type")
        if not isinstance(record.get("media_type"), str) or not isinstance(
            record.get("data"), str
        ):
            raise _RecordError("invalid base64 media source")
    elif kind == "url":
        if not isinstance(record.get("url"), str):
            raise _RecordError("invalid url media source")


# Content is ("text", str) | ("blocks", [_Block]) | ("block", _Block).
def _decode_content(raw: object) -> tuple[str, Any]:
    if isinstance(raw, str):
        return ("text", raw)
    if isinstance(raw, list):
        return ("blocks", [_Block(item) for item in raw])
    if isinstance(raw, dict):
        return ("block", _Block(raw))
    raise _RecordError("content has an unknown shape")


def _flatten_content(content: tuple[str, Any]) -> str | None:
    kind, value = content
    if kind == "text":
        return str(value)
    if kind == "block":
        return value.flatten()
    parts = []
    for block in value:
        flat = block.flatten()
        if flat is not None:
            parts.append(flat)
    if not parts:
        return None
    return "\n".join(parts)


def _projected_content(
    content: tuple[str, Any],
) -> tuple[str, str | None] | None:
    flat = _flatten_content(content)
    if flat is None:
        return None
    kind, value = content
    if kind == "block" and value.kind in _CONTEXT_KINDS:
        return flat, ""
    if kind == "blocks" and any(block.kind in _CONTEXT_KINDS for block in value):
        projection = "\n".join(
            part
            for block in value
            if block.kind not in _CONTEXT_KINDS
            for part in [block.flatten()]
            if part is not None
        )
        return flat, projection
    return flat, None


def _content_tools(
    content: tuple[str, Any],
) -> tuple[list[ToolCallActivity], list[ToolResultActivity]]:
    kind, value = content
    calls: list[ToolCallActivity] = []
    results: list[ToolResultActivity] = []
    blocks = [value] if kind == "block" else value if kind == "blocks" else []
    for block in blocks:
        block_calls, block_results = block.tools()
        calls.extend(block_calls)
        results.extend(block_results)
    return calls, results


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
                    _opt_str(item_record, "image_url")
                    markers += 1
                elif item_kind == "local_image":
                    _req_str(item_record, "path")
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


# ---------------------------------------------------------------------------
# Extraction (parsers/codex.rs)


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


# ---------------------------------------------------------------------------
# The fold pass (parsers/fold.rs) over the prefix capture


def _folder(path: str) -> str:
    if path.startswith("\\\\?\\UNC\\"):
        return "\\\\" + path[len("\\\\?\\UNC\\") :]
    if path.startswith("\\\\?\\"):
        return path[len("\\\\?\\") :]
    return path


_GIT_CACHE: dict[str, str | None] = {}


def _repository_origin(project: str) -> str | None:
    if project not in _GIT_CACHE:
        result: str | None = None
        if Path(project).is_absolute():
            try:
                output = subprocess.run(
                    ["git", "-C", project, "config", "--get", "remote.origin.url"],
                    capture_output=True,
                    timeout=10,
                    check=False,
                )
            except (OSError, subprocess.TimeoutExpired):
                output = None
            if output is not None and output.returncode == 0:
                url = output.stdout.decode("utf-8", errors="strict").strip()
                result = url or None
        _GIT_CACHE[project] = result
    return _GIT_CACHE[project]


def _skippable_event(raw: bytes) -> bool:
    """records::codex skip: an oversized lifecycle mirror, not dialogue."""

    try:
        envelope = json.loads(raw)
    except ValueError:
        return False
    if not isinstance(envelope, dict):
        return False
    payload = envelope.get("payload")
    if not isinstance(payload, dict):
        return False
    if envelope.get("type") == "event_msg":
        if payload.get("type") != "item_completed":
            return False
        item = payload.get("item")
        return isinstance(item, dict) and item.get("type") in (
            "FileChange",
            "CommandExecution",
        )
    if envelope.get("type") == "compacted":
        return (
            payload.get("replacement_history") is not None
            and payload.get("message") is not None
        )
    return False


def _parse(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    path = located.path
    diagnostics = ReadDiagnostics()
    rejected_count = 0
    readable_after = False
    extractor = _Extractor()
    session_id: str | None = None
    project: str | None = None
    repository: str | None = None
    messages: list[Message | ToolCall | ToolResult] = []
    summary_title: str | None = None
    summary_created: int | None = None
    summary_updated: int | None = None

    for number, line_bytes in complete_json_lines(path):
        if len(line_bytes) > MAX_RECORD_BYTES:
            if _skippable_event(line_bytes):
                continue
            raise _HardError("provider record exceeds the 8 MiB ingestion limit")
        try:
            line = line_bytes.decode("utf-8")
        except UnicodeDecodeError:
            if _skippable_event(line_bytes):
                continue
            raise _HardError("provider history contains invalid UTF-8") from None
        if not line.strip():
            continue
        try:
            value = json.loads(
                line,
                parse_constant=lambda constant: (_ for _ in ()).throw(
                    ValueError(constant)
                ),
            )
        except ValueError:
            value = _ABSENT
        if value is _ABSENT:
            failure = serde_json_error(line_bytes)
            column, category = failure if failure is not None else (1, "syntax")
            diagnostics.record(
                provider=PROVIDER,
                source=str(path),
                line=number,
                column=column,
                category=category,  # type: ignore[arg-type]
            )
            rejected_count += 1
            readable_after = False
            continue
        try:
            record = _Record(value)
        except _RecordError:
            diagnostics.record(
                provider=PROVIDER,
                source=str(path),
                line=number,
                column=len(line_bytes),
                category="data",
            )
            rejected_count += 1
            readable_after = False
            continue
        readable_after = rejected_count != 0
        # capture_metadata: the first non-empty cwd / repository wins.
        meta_cwd = (
            record.payload.cwd
            if record.kind == "session_meta" and record.payload
            else record.cwd
        )
        meta_repository = (
            record.payload.repository_url
            if record.kind == "session_meta" and record.payload
            else record.repository_url
        )
        if project is None and meta_cwd:
            project = _folder(meta_cwd)
        if repository is None and meta_repository:
            repository = meta_repository
        if session_id is None and record.kind == "session_meta":
            payload = record.payload
            if payload is not None:
                session_id = payload.id or payload.session_id
        extracted = extractor.next(record)
        if extracted is None:
            continue
        if not extracted.content.strip():
            continue
        projection = (
            extracted.dialogue_text
            if extracted.dialogue_text is not None
            else extracted.content
        )
        clean = dialogue.visible(extracted.role, projection)
        if clean != projection:
            extracted.dialogue_text = clean
        if session_id is None and extracted.session_id is not None:
            session_id = extracted.session_id
        ordinal = len(messages)
        key = extracted.source_id or str(ordinal)
        message = Message(
            id=stable_id("message", [PROVIDER, str(path), key]),
            role=extracted.role,
            text=extracted.content,
            dialogue_text=extracted.dialogue_text,
            at=extracted.created_at,
            model_requested=extracted.model_requested,
            tool_calls=extracted.tool_calls,
            tool_results=extracted.tool_results,
        )
        messages.append(message)
        if extracted.created_at is not None:
            summary_created = (
                extracted.created_at
                if summary_created is None
                else min(summary_created, extracted.created_at)
            )
            summary_updated = (
                extracted.created_at
                if summary_updated is None
                else max(summary_updated, extracted.created_at)
            )
        if summary_title is None and extracted.role == "user":
            summary_title = dialogue.title(projection)

    if (rejected_count and not readable_after) or not messages:
        return None, diagnostics
    chat_id = session_id or stable_id("session", [PROVIDER, str(path)])
    if repository is None and project is not None:
        repository = _repository_origin(project)
    chat = Chat(
        id=chat_id,
        title=summary_title,
        project=project,
        repository=repository,
        started_at=summary_created,
        updated_at=summary_updated,
        messages=messages,
    )
    return chat, diagnostics


register(
    "codex-rollouts",
    module="mash.connectors.codex",
    rust_provider="codex",
)


if __name__ == "__main__":
    main()

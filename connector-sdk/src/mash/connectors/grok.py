"""GROK reader: Cursor Agent, Cursor IDE and Grok Build session stores.

A faithful port of the Rust reader in `crates/mash-ingest/src/cursor.rs`
(the Agent blob store), `cursor/store.rs`, `cursor/models.rs`,
`cursor/proto.rs`, `cursor/text.rs`, `cursor/evidence.rs`, the IDE
composer reader in `cursor/ide.rs` with `cursor/ide/{store,models,
history,workspace}.rs`, and the Grok Build reader of the TG-008 delta in
`cursor/grok.rs` with `cursor/grok/{store,models}.rs`. One physical store
holds one of three layouts, selected by its schema exactly as the Rust
`Format` detection selects it: `meta`+`blobs` tables are a Cursor Agent
store; `ItemTable`+`cursorDiskKV` holding the agent host's session
manifest is a Grok Build store; the same table pair without a manifest
is a Cursor IDE store; an `ItemTable` alone is plain workspace state and
holds no sources.

Per James's naming decision (Dec 25, 2026) the family is GROK: the
Cursor layouts keep the Rust reader's `cursor` identity strings, and the
Grok Build layout uses `grok`, exactly as the TG-008 sources do.

Named approximations: a message role outside the SDK's five literals
(Rust `Role::Other`, e.g. an IDE bubble kind rendered as
`cursor-message-type-<n>`) fails the read, as the SDK cannot carry it;
retained-size accounting uses encoded lengths where Rust uses string
capacities, which only moves the 32 MiB retained-replay limit.
"""

from __future__ import annotations

import base64
import hashlib
import json
import sqlite3
from collections import deque
from collections.abc import Iterator
from pathlib import Path
from typing import Any, cast
from urllib.parse import unquote_to_bytes, urlsplit

from mash.connector import (
    Chat,
    Execution,
    Message,
    ReadDiagnostics,
    Role,
    Source,
    SubagentInfo,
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
    Dependency,
    Located,
    compact_json,
    discover_from,
    fold_dependencies,
    parse_rfc3339_ms,
    read_stable,
    sqlite_read_only,
    stamp_session_store,
)
from mash.connectors.registry import register

CURSOR = "cursor"
GROK = "grok"
_MAX_NODES = 65_536
_MAX_DEPTH = 128
_BLOB_BYTES = 8 * 1024 * 1024
_STORE_BUDGET = 64 * 1024 * 1024
_FIELD_BUDGET = 65_536
_RETAINED_LIMIT = 32 * 1024 * 1024
_MAX_MESSAGES = 65_536
_ABSENT: Any = object()
_ROLES = {"user", "assistant", "system", "developer", "tool"}


class _HardError(Exception):
    """A parse failure the Rust reader reports as `failed/read_failed`."""


def _invalid(message: str) -> _HardError:
    return _HardError(message)


# ---------------------------------------------------------------------------
# Strict JSON (records::decode) and typed field access


def _parse_json(data: bytes) -> Any:
    if len(data) > MAX_RECORD_BYTES:
        raise _invalid("provider JSON exceeds the 8 MiB ingestion limit")
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        raise _invalid("provider history contains invalid UTF-8") from None

    def _constant(value: str) -> Any:
        raise ValueError(value)

    try:
        value = json.loads(text, parse_constant=_constant)
    except (ValueError, RecursionError):
        raise _invalid("invalid provider JSON") from None
    _check_structure(value)
    return value


def _check_structure(value: Any) -> None:
    remaining = _MAX_NODES
    stack: list[tuple[Any, int]] = [(value, 1)]
    while stack:
        node, depth = stack.pop()
        if depth > _MAX_DEPTH:
            raise _invalid("provider JSON exceeds the structural ingestion limit")
        remaining -= 1
        if remaining < 0:
            raise _invalid("provider JSON exceeds the structural ingestion limit")
        if isinstance(node, dict):
            for _key, item in node.items():
                remaining -= 1
                if remaining < 0:
                    raise _invalid(
                        "provider JSON exceeds the structural ingestion limit"
                    )
                stack.append((item, depth + 1))
        elif isinstance(node, list):
            stack.extend((item, depth + 1) for item in node)


def _is_int(value: object) -> bool:
    return type(value) is int


def _req_dict(value: Any, what: str) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise _invalid(f"{what} is not an object")
    return value


def _req_str(record: dict[str, Any], key: str, what: str) -> str:
    value = record.get(key, _ABSENT)
    if not isinstance(value, str):
        raise _invalid(f"{what} field {key} is not a string")
    return value


def _opt_str(record: dict[str, Any], key: str, what: str) -> str | None:
    value = record.get(key)
    if value is None:
        return None
    if not isinstance(value, str):
        raise _invalid(f"{what} field {key} is not a string")
    return value


def _req_int(record: dict[str, Any], key: str, what: str) -> int:
    value = record.get(key, _ABSENT)
    if not _is_int(value):
        raise _invalid(f"{what} field {key} is not an integer")
    return value  # type: ignore[return-value]


def _opt_int(record: dict[str, Any], key: str, what: str) -> int | None:
    value = record.get(key)
    if value is None:
        return None
    if not _is_int(value):
        raise _invalid(f"{what} field {key} is not an integer")
    return value  # type: ignore[return-value]


def _opt_bool(record: dict[str, Any], key: str, what: str) -> bool | None:
    value = record.get(key)
    if value is None:
        return None
    if type(value) is not bool:
        raise _invalid(f"{what} field {key} is not a boolean")
    return value


def _def_bool(record: dict[str, Any], key: str, what: str) -> bool:
    value = record.get(key, False)
    if type(value) is not bool:
        raise _invalid(f"{what} field {key} is not a boolean")
    return value


# ---------------------------------------------------------------------------
# Labels, platform paths, uniqueness (cursor.rs / platform.rs)


def _label(value: str | None) -> str | None:
    """cursor::label: control characters become spaces; blank/oversized is none."""

    if value is None:
        return None
    # Rust `char::is_control` covers the Cc category only.
    label = "".join(" " if _is_control(char) else char for char in value).strip()
    if not label or len(label.encode()) > 4096:
        return None
    return label


def _is_control(char: str) -> bool:
    code = ord(char)
    return code < 32 or 127 <= code <= 159


def _is_drive_path(path: str) -> bool:
    return (
        len(path) >= 3
        and path[0].isascii()
        and path[0].isalpha()
        and path[1] == ":"
        and path[2] in "\\/"
    )


def _upper_drive(path: str) -> str:
    if _is_drive_path(path):
        return path[0].upper() + path[1:]
    return path


def _percent_decode(text: str) -> str | None:
    try:
        return unquote_to_bytes(text).decode("utf-8")
    except (UnicodeDecodeError, ValueError):
        return None


def _uri_path(path: str) -> str | None:
    if not path.startswith("/"):
        return None
    return path


def _file_uri_path(uri: str) -> str | None:
    """platform::file_uri_path on a non-Windows reader."""

    try:
        parts = urlsplit(uri)
    except ValueError:
        return None
    if parts.scheme != "file":
        return None
    if parts.netloc not in ("", "localhost"):
        return None
    decoded = _percent_decode(parts.path)
    if decoded is None or not decoded.startswith("/"):
        return None
    return _upper_drive(decoded)


def _unique(values: Iterator[str]) -> str | None:
    found = set(values)
    if len(found) == 1:
        return found.pop()
    return None


def _modified_ms(path: Path) -> int | None:
    try:
        return path.stat().st_mtime_ns // 1_000_000
    except OSError:
        return None


def _session_scope(path: Path, agent_id: str) -> str:
    grandparent = path.parent.parent
    if grandparent == path.parent or grandparent == grandparent.parent:
        return agent_id
    folder = grandparent.name
    if not folder:
        return agent_id
    return f"{folder}/{agent_id}"


# ---------------------------------------------------------------------------
# Protobuf wire layer (prost decoding for the pinned cursor/proto.rs shapes)
#
# A parsed message is a list of (tag, wire, value) in wire order: an int
# for varint/fixed fields, bytes for length-delimited ones. Singular
# scalars take the last occurrence; oneof variants take the last
# occurrence across the whole variant set.

type _Field = tuple[int, int, int | bytes]
type _Fields = list[_Field]

_WIRE_VARINT = 0
_WIRE_FIXED64 = 1
_WIRE_LENGTH = 2
_WIRE_GROUP_START = 3
_WIRE_GROUP_END = 4
_WIRE_FIXED32 = 5


def _varint(data: bytes, index: int) -> tuple[int, int]:
    result = 0
    shift = 0
    while True:
        if index >= len(data) or shift >= 70:
            raise _invalid("invalid protobuf varint")
        byte = data[index]
        index += 1
        result |= (byte & 0x7F) << shift
        if not byte & 0x80:
            return result, index
        shift += 7
        if shift >= 70:
            raise _invalid("invalid protobuf varint")


def _skip(data: bytes, index: int, wire: int) -> int:
    if wire == _WIRE_VARINT:
        _, index = _varint(data, index)
        return index
    if wire == _WIRE_FIXED64:
        end = index + 8
    elif wire == _WIRE_FIXED32:
        end = index + 4
    elif wire == _WIRE_LENGTH:
        size, index = _varint(data, index)
        end = index + size
    elif wire == _WIRE_GROUP_START:
        while True:
            if index >= len(data):
                raise _invalid("truncated protobuf group")
            key, index = _varint(data, index)
            tag, inner_wire = key >> 3, key & 7
            if tag == 0 or inner_wire > 5:
                raise _invalid("invalid protobuf key")
            if inner_wire == _WIRE_GROUP_END:
                return index
            index = _skip(data, index, inner_wire)
    else:
        raise _invalid("invalid protobuf wire type")
    if end > len(data):
        raise _invalid("truncated protobuf field")
    return end


def _parse_fields(data: bytes) -> _Fields:
    fields: _Fields = []
    index = 0
    while index < len(data):
        key, index = _varint(data, index)
        tag, wire = key >> 3, key & 7
        if tag == 0 or wire > 5 or wire == _WIRE_GROUP_END:
            raise _invalid("invalid protobuf key")
        if wire == _WIRE_VARINT:
            value, index = _varint(data, index)
            fields.append((tag, wire, value))
        elif wire == _WIRE_LENGTH:
            size, index = _varint(data, index)
            end = index + size
            if end > len(data):
                raise _invalid("truncated protobuf message")
            fields.append((tag, wire, data[index:end]))
            index = end
        elif wire in (_WIRE_FIXED64, _WIRE_FIXED32):
            size = 8 if wire == _WIRE_FIXED64 else 4
            end = index + size
            if end > len(data):
                raise _invalid("truncated protobuf field")
            fields.append((tag, wire, int.from_bytes(data[index:end], "little")))
            index = end
        else:
            end = _skip(data, index, wire)
            fields.append((tag, wire, data[index:end]))
            index = end
    return fields


def _inspect(data: bytes, nested: tuple[int, ...], budget: list[int]) -> None:
    """cursor/store.rs::inspect: count fields before prost allocates."""

    index = 0
    while index < len(data):
        budget[0] -= 1
        if budget[0] < 0:
            raise _invalid("protobuf field limit exceeded")
        key, index = _varint(data, index)
        tag, wire = key >> 3, key & 7
        if tag == 0 or wire > 5:
            raise _invalid("invalid protobuf key")
        if wire == _WIRE_LENGTH and tag in nested:
            size, index = _varint(data, index)
            end = index + size
            if end > len(data):
                raise _invalid("truncated protobuf field")
            _inspect(data[index:end], (), budget)
            index = end
        else:
            index = _skip(data, index, wire)


def _occurrences(fields: _Fields, tag: int, wire: int) -> list[int | bytes]:
    return [value for found, kind, value in fields if found == tag and kind == wire]


def _last(fields: _Fields, tag: int, wire: int) -> int | bytes | None:
    values = _occurrences(fields, tag, wire)
    if not values:
        if any(found == tag for found, _, _ in fields):
            raise _invalid("invalid native message wire type")
        return None
    return values[-1]


def _bytes_list(fields: _Fields, tag: int) -> list[bytes]:
    values: list[bytes] = []
    for value in _occurrences(fields, tag, _WIRE_LENGTH):
        assert isinstance(value, bytes)
        values.append(value)
    return values


def _string_last(fields: _Fields, tag: int) -> str:
    value = _last(fields, tag, _WIRE_LENGTH)
    if value is None:
        return ""
    assert isinstance(value, bytes)
    try:
        return value.decode("utf-8")
    except UnicodeDecodeError:
        raise _invalid("invalid native protobuf string") from None


def _string_opt(fields: _Fields, tag: int) -> str | None:
    value = _last(fields, tag, _WIRE_LENGTH)
    if value is None:
        return None
    assert isinstance(value, bytes)
    try:
        return value.decode("utf-8")
    except UnicodeDecodeError:
        raise _invalid("invalid native protobuf string") from None


def _u64_opt(fields: _Fields, tag: int) -> int | None:
    value = _last(fields, tag, _WIRE_VARINT)
    if value is None:
        return None
    assert isinstance(value, int)
    return value


def _bool_opt(fields: _Fields, tag: int) -> bool | None:
    value = _u64_opt(fields, tag)
    return None if value is None else value != 0


def _i32_opt(fields: _Fields, tag: int) -> int | None:
    value = _u64_opt(fields, tag)
    if value is None:
        return None
    value &= (1 << 32) - 1
    return value - (1 << 32) if value >= 1 << 31 else value


class _ProtoRoot:
    def __init__(self, fields: _Fields) -> None:
        self.messages = _bytes_list(fields, 1)
        self.turns = _bytes_list(fields, 8)
        self.workspaces = [
            self._string(value) for value in _occurrences(fields, 9, _WIRE_LENGTH)
        ]
        self.archives = _bytes_list(fields, 13)
        self.repositories: list[str] = []
        for raw in _bytes_list(fields, 21):
            self.repositories.append(_string_last(_parse_fields(raw), 1))
        self.started_at = _u64_opt(fields, 26)

    @staticmethod
    def _string(value: int | bytes) -> str:
        assert isinstance(value, bytes)
        try:
            return value.decode("utf-8")
        except UnicodeDecodeError:
            raise _invalid("invalid native protobuf string") from None


def _decode_root(data: bytes) -> _ProtoRoot:
    return _ProtoRoot(_parse_fields(data))


def _proto_timestamp(value: int | None) -> int | None:
    """evidence::timestamp: a u64 millisecond count must fit an i64."""

    if value is None:
        return None
    if value >= 1 << 63:
        raise _invalid("native timestamp exceeds milliseconds range")
    return value


# ---------------------------------------------------------------------------
# The Vercel message model (cursor/models.rs)


class _Part:
    def __init__(self, kind: str, **fields: Any) -> None:
        self.kind = kind
        self.__dict__.update(fields)


class _NativeMessage:
    def __init__(self, role: Role, content: Any, summary: bool) -> None:
        self.role = role
        # content: a str, or a list[_Part]
        self.content = content
        self.is_summary = summary


def _decode_part(raw: Any) -> _Part:
    record = _req_dict(raw, "message part")
    kind = record.get("type")
    if not isinstance(kind, str):
        raise _invalid("message part type is not a string")
    if kind == "text":
        return _Part("text", text=_req_str(record, "text", "text part"))
    if kind == "reasoning":
        return _Part("reasoning", text=_req_str(record, "text", "reasoning part"))
    if kind == "redacted-reasoning":
        return _Part("redacted")
    if kind == "tool-call":
        if "args" not in record:
            raise _invalid("tool-call part has no args")
        return _Part(
            "tool-call",
            tool_call_id=_opt_str(record, "toolCallId", "tool-call part"),
            tool_name=_req_str(record, "toolName", "tool-call part"),
            args=record["args"],
        )
    if kind == "tool-result":
        return _Part(
            "tool-result",
            tool_call_id=_opt_str(record, "toolCallId", "tool-result part"),
            tool_name=_req_str(record, "toolName", "tool-result part"),
            result=record.get("result"),
            is_error=_opt_bool(record, "isError", "tool-result part"),
        )
    if kind == "file":
        return _Part("file", filename=_opt_str(record, "filename", "file part"))
    if kind == "image":
        return _Part("image")
    return _Part("unknown")


def _decode_message(data: bytes) -> _NativeMessage:
    record = _req_dict(_parse_json(data), "native message")
    role = record.get("role")
    if not isinstance(role, str):
        raise _invalid("native message role is not a string")
    if role not in _ROLES:
        raise _invalid(f"native message role {role!r} is outside the SDK roles")
    content = record.get("content", _ABSENT)
    if isinstance(content, str):
        decoded: Any = content
    elif isinstance(content, list):
        decoded = [_decode_part(part) for part in content]
    else:
        raise _invalid("native message content is neither text nor parts")
    summary = False
    options = record.get("providerOptions")
    if options is not None:
        options = _req_dict(options, "providerOptions")
        cursor = options.get("cursor")
        if cursor is not None:
            cursor = _req_dict(cursor, "providerOptions.cursor")
            summary = _def_bool(cursor, "isSummary", "providerOptions.cursor")
    return _NativeMessage(cast("Role", role), decoded, summary)


# ---------------------------------------------------------------------------
# Display text (cursor/text.rs)

_CONTEXT_TAGS: tuple[str, ...] = (
    "user_info",
    "project_layout",
    "rules",
    "always_applied_workspace_rules",
    "agent_requestable_workspace_rules",
    "user_rules",
    "agent_skills",
    "available_skills",
    "cloud_instructions",
    "cloud_task_instructions",
    "open_and_recently_viewed_files",
    "system_reminder",
    "system-reminder",
    "instructions_update",
    "mcp_instructions",
    "mcp_file_system",
    "mcp_file_system_servers",
    "git_status",
    "agent_transcripts",
    "cursor_rules_context",
    "attached_files",
    "system_notification",
    "task_notification",
    "agent_notification",
)


def _projection(role: str, text: str) -> str:
    clean = dialogue.without_context_blocks(text, _CONTEXT_TAGS)
    clean = dialogue.without_context_blocks(clean, ("think", "thinking"))
    return dialogue.visible(role, clean).strip()


def _first_text(message: _NativeMessage) -> str | None:
    if isinstance(message.content, str):
        return message.content
    for part in message.content:
        if part.kind == "text":
            return part.text
    return None


def _working_directory(message: _NativeMessage) -> str | None:
    text = _first_text(message)
    if text is None:
        return None
    _, found, rest = text.partition("<user_info>")
    if not found:
        return None
    block, found, _ = rest.partition("</user_info>")
    if not found:
        return None
    for line in block.splitlines():
        line = line.strip()
        for prefix in ("Current working directory:", "Workspace Path:"):
            if line.startswith(prefix):
                path = line[len(prefix) :].strip()
                if path.startswith("/") or _is_drive_path(path):
                    return path
                break
    return None


def _spoken(message: _NativeMessage) -> str:
    if isinstance(message.content, str):
        text = message.content
    else:
        text = "".join(part.text for part in message.content if part.kind == "text")
    return _projection(message.role, text)


class _Entry:
    def __init__(
        self,
        role: Role,
        canonical: str,
        projection: str,
        call: ToolCallActivity | None = None,
        result: ToolResultActivity | None = None,
    ) -> None:
        self.role = role
        self.canonical = canonical
        self.projection = projection
        self.call = call
        self.result = result

    def retained(self) -> int:
        total = len(self.canonical.encode()) + len(self.projection.encode()) + 512
        for activity in (self.call, self.result):
            if activity is not None:
                total += 256
        return total


def _entries(message: _NativeMessage) -> list[_Entry]:
    entries: list[_Entry] = []
    prose_canonical: list[str] = []
    prose_projection: list[str] = []

    def flush() -> None:
        canonical = "".join(prose_canonical)
        if not canonical:
            return
        projection = _projection(message.role, "".join(prose_projection))
        entries.append(_Entry(message.role, canonical, projection))
        prose_canonical.clear()
        prose_projection.clear()

    def context(text: str) -> None:
        if prose_canonical:
            prose_canonical.append("\n")
        prose_canonical.append(text)
        prose_canonical.append("\n")

    if isinstance(message.content, str):
        prose_canonical.append(message.content)
        prose_projection.append(message.content)
    else:
        for part in message.content:
            if part.kind == "text":
                prose_canonical.append(part.text)
                prose_projection.append(part.text)
            elif part.kind == "file":
                context(f"File: {part.filename or 'attachment'}")
            elif part.kind == "image":
                context("Image attachment")
            elif part.kind == "unknown":
                context("Unknown message part")
            elif part.kind == "redacted":
                pass
            elif part.kind == "reasoning":
                flush()
                if part.text.strip():
                    entries.append(_Entry("assistant", f"[Thinking] {part.text}", ""))
            elif part.kind == "tool-call":
                flush()
                entries.append(
                    _Entry(
                        "assistant",
                        f"Tool: {part.tool_name}\n{compact_json(part.args)}",
                        "",
                        call=ToolCallActivity(
                            name=_label(part.tool_name),
                            call_id=_label(part.tool_call_id),
                            input=part.args,
                        ),
                    )
                )
            elif part.kind == "tool-result":
                flush()
                result = part.result
                if isinstance(result, str):
                    output = result
                elif result is None:
                    output = ""
                else:
                    output = compact_json(result)
                if not output.strip():
                    output = f"Tool result: {part.tool_name}"
                entries.append(
                    _Entry(
                        "tool",
                        output,
                        "",
                        result=ToolResultActivity(
                            call_id=_label(part.tool_call_id),
                            is_error=part.is_error,
                        ),
                    )
                )
    flush()
    return entries


# ---------------------------------------------------------------------------
# Recorded turn evidence (cursor/evidence.rs)


def _evidence_key(role: str, text: str) -> str:
    return stable_id("cursor-evidence", [role, text])


def _boundaries(
    status: str | None, start: int | None, end: int | None
) -> Execution | None:
    """Execution::boundaries(...).present() with SDK field names."""

    started = start if start is not None and start >= 0 else None
    completed = end if end is not None and end >= 0 else None
    duration = None
    if started is not None and completed is not None and completed >= started:
        duration = completed - started
    if status is None and started is None and completed is None and duration is None:
        return None
    return Execution(
        status=status,
        duration_ms=duration,
        started_at=started,
        completed_at=completed,
        duration_source="execution_boundaries" if duration is not None else None,
    )


class _Recorded:
    def __init__(self) -> None:
        self.dialogue: dict[str, deque[tuple[bool, int | None]]] = {}
        self.tools: dict[str, Execution | None] = {}

    def push(
        self, role: str, content: str, visible: bool, timestamp: int | None
    ) -> None:
        key = _evidence_key(role, _projection(role, content))
        self.dialogue.setdefault(key, deque()).append((visible, timestamp))

    def tool(self, fields: _Fields) -> None:
        call_id = _label(_string_last(fields, 57))
        if call_id is None:
            return
        execution = _boundaries(
            None,
            _proto_timestamp(_u64_opt(fields, 59)),
            _proto_timestamp(_u64_opt(fields, 60)),
        )
        if call_id in self.tools:
            self.tools[call_id] = None
        else:
            self.tools[call_id] = execution

    def apply(self, entry: _Entry) -> None:
        call = entry.call
        if call is not None and call.call_id is not None:
            entry.call = ToolCallActivity(
                name=call.name,
                call_id=call.call_id,
                input=call.input,
                execution=self.tools.get(call.call_id),
            )
        result = entry.result
        if result is not None and result.call_id is not None:
            entry.result = ToolResultActivity(
                call_id=result.call_id,
                is_error=result.is_error,
                execution=self.tools.get(result.call_id),
            )


def _oneof(fields: _Fields, tags: tuple[int, ...]) -> tuple[int, bytes] | None:
    chosen: tuple[int, bytes] | None = None
    for tag, wire, value in fields:
        if tag in tags:
            if wire != _WIRE_LENGTH:
                raise _invalid("invalid native oneof wire type")
            assert isinstance(value, bytes)
            chosen = (tag, value)
    return chosen


def _recorded_current(store: _AgentStore, root: _ProtoRoot) -> _Recorded:
    recorded = _Recorded()
    for turn_id in root.turns:
        turn_fields = store.protobuf_fields(turn_id, (1,))
        kind = _oneof(turn_fields, (1, 2))
        if kind is None or kind[0] != 1:
            continue
        turn = _parse_fields(kind[1])
        user_id = _last(turn, 1, _WIRE_LENGTH)
        if user_id is None:
            raise _invalid("agent turn has no user record")
        assert isinstance(user_id, bytes)
        steps = _bytes_list(turn, 2)
        # AgentTurn.user is a blob identity, as the steps are: the User
        # record is itself a stored protobuf blob (evidence.rs).
        user = store.protobuf_fields(user_id, ())
        text = _string_last(user, 1)
        text_blob = _last(user, 18, _WIRE_LENGTH)
        if text_blob is not None:
            assert isinstance(text_blob, bytes)
            raw = store.blob(text_blob)
            try:
                external = raw.decode("utf-8")
            except UnicodeDecodeError:
                raise _invalid("invalid external user text") from None
            if text and text != external:
                raise _invalid("external and inline user text disagree")
            content = external
        else:
            content = text
        simulated = _bool_opt(user, 5)
        reason = _i32_opt(user, 9)
        visible = (
            simulated is not True
            and (reason is None or reason == 0)
            and _string_opt(user, 27) is None
        )
        started = _u64_opt(user, 25)
        completed = _u64_opt(user, 26)
        recorded.push(
            "user",
            content,
            visible,
            _proto_timestamp(started if started is not None else completed),
        )
        for step_id in steps:
            step_fields = store.protobuf_fields(step_id, (1, 2))
            step_kind = _oneof(step_fields, (1, 2, 3))
            if step_kind is None:
                continue
            if step_kind[0] == 1:
                assistant = _parse_fields(step_kind[1])
                a_started = _u64_opt(assistant, 2)
                a_completed = _u64_opt(assistant, 3)
                recorded.push(
                    "assistant",
                    _string_last(assistant, 1),
                    True,
                    _proto_timestamp(
                        a_started if a_started is not None else a_completed
                    ),
                )
            elif step_kind[0] == 2:
                recorded.tool(_parse_fields(step_kind[1]))
    return recorded


# ---------------------------------------------------------------------------
# Stores and format detection (cursor.rs::format, cursor/store.rs,
# cursor/ide/store.rs, cursor/grok/store.rs)


def _tables(connection: sqlite3.Connection) -> set[str]:
    rows = connection.execute(
        "SELECT name FROM sqlite_master WHERE type='table' "
        "AND name IN ('meta','blobs','ItemTable','cursorDiskKV')"
    ).fetchall()
    return {row[0] for row in rows}


def _has_manifest(connection: sqlite3.Connection) -> bool:
    try:
        row = connection.execute(
            "SELECT EXISTS(SELECT 1 FROM ItemTable WHERE key=?)",
            ("agentHost:sessionManifest",),
        ).fetchone()
    except sqlite3.Error:
        return False
    return bool(row and row[0])


def _format(path: Path) -> str:
    """cursor.rs::format with the TG-008 Grok arm: agent | ide | grok | workspace."""

    connection = sqlite_read_only(path)
    try:
        names = _tables(connection)
        agent = "meta" in names and "blobs" in names
        pair = "ItemTable" in names and "cursorDiskKV" in names
        if agent and not pair:
            return "agent"
        if pair and not agent:
            return "grok" if _has_manifest(connection) else "ide"
        if not agent and not pair and names == {"ItemTable"}:
            return "workspace"
        raise _invalid("unsupported or ambiguous Cursor storage schema")
    finally:
        connection.close()


class _BlobStore:
    """The bounded content-addressed blob reads both native stores share."""

    def __init__(self, connection: sqlite3.Connection) -> None:
        self.connection = connection
        self.remaining = _STORE_BUDGET
        self.reads = 0

    def _spend(self, data: bytes) -> bytes:
        self.remaining -= len(data)
        if self.remaining < 0:
            raise _invalid("reachable history exceeds the 64 MiB read budget")
        return data


class _AgentStore(_BlobStore):
    def __init__(self, path: Path) -> None:
        connection = sqlite_read_only(path)
        super().__init__(connection)
        version = connection.execute("PRAGMA user_version").fetchone()[0]
        if version != 1:
            connection.close()
            raise _invalid("Cursor Agent: unsupported native Agent store version")

    def close(self) -> None:
        self.connection.close()

    def metadata(self) -> dict[str, Any]:
        row = self.connection.execute(
            "SELECT CASE WHEN length(value)<=16777216 THEN value END "
            "FROM meta WHERE key='0'"
        ).fetchone()
        if row is None or row[0] is None:
            raise _invalid("Cursor Agent: missing or oversized native metadata")
        try:
            raw = bytes.fromhex(row[0])
        except ValueError:
            raise _invalid("Cursor Agent: invalid native metadata encoding") from None
        record = _req_dict(_parse_json(raw), "native metadata")
        metadata: dict[str, Any] = {
            "agent_id": _req_str(record, "agentId", "metadata"),
            "latest_root_blob_id": _req_str(record, "latestRootBlobId", "metadata"),
            "name": _req_str(record, "name", "metadata"),
            "created_at": _req_int(record, "createdAt", "metadata"),
        }
        child = record.get("subagentInfo")
        if child is not None:
            child = _req_dict(child, "subagentInfo")
            metadata["subagent"] = {
                key: _req_str(child, key, "subagentInfo")
                for key in (
                    "parentAgentId",
                    "rootParentAgentId",
                    "toolCallId",
                    "type",
                )
            }
        if not metadata["agent_id"].strip() or metadata["created_at"] < 0:
            raise _invalid("Cursor Agent: invalid native session identity or timestamp")
        if "subagent" in metadata and any(
            not value.strip() for value in metadata["subagent"].values()
        ):
            raise _invalid("Cursor Agent: invalid native subagent metadata")
        return metadata

    def blob(self, blob_id: bytes) -> bytes:
        if len(blob_id) != 32 or self.reads == 65_536:
            raise _invalid(
                "Cursor Agent: invalid blob identity or too many reachable blobs"
            )
        self.reads += 1
        row = self.connection.execute(
            "SELECT CASE WHEN length(data)<=8388608 THEN data END "
            "FROM blobs WHERE id=?",
            (blob_id.hex(),),
        ).fetchone()
        if row is None or row[0] is None:
            raise _invalid("Cursor Agent: missing or oversized reachable blob")
        data = bytes(row[0])
        self._spend(data)

        if hashlib.sha256(data).digest() != blob_id:
            raise _invalid("Cursor Agent: reachable blob digest mismatch")
        return data

    def protobuf_fields(self, blob_id: bytes, nested: tuple[int, ...]) -> _Fields:
        data = self.blob(blob_id)
        _inspect(data, nested, [_FIELD_BUDGET])
        return _parse_fields(data)


class _GrokStore(_BlobStore):
    def __init__(self, path: Path) -> None:
        super().__init__(sqlite_read_only(path))

    def close(self) -> None:
        self.connection.close()

    def manifest(self) -> dict[str, Any]:
        row = self.connection.execute(
            "SELECT CASE WHEN length(CAST(value AS BLOB))<=1048576 "
            "THEN CAST(value AS BLOB) END FROM ItemTable WHERE key=?",
            ("agentHost:sessionManifest",),
        ).fetchone()
        if row is None or row[0] is None:
            raise _invalid("Grok Build: missing or oversized session manifest")
        record = _req_dict(_parse_json(bytes(row[0])), "session manifest")
        manifest: dict[str, Any] = {
            "session_id": _req_str(record, "sessionId", "manifest"),
            "created_at_ms": _req_int(record, "createdAtMs", "manifest"),
            "latest_root_blob_id_hex": _opt_str(
                record, "latestRootBlobIdHex", "manifest"
            ),
        }
        if not manifest["session_id"].strip() or manifest["created_at_ms"] < 0:
            raise _invalid("Grok Build: invalid session identity or timestamp")
        return manifest

    def blob(self, blob_id: bytes) -> bytes:
        if len(blob_id) != 32 or self.reads == 65_536:
            raise _invalid(
                "Grok Build: invalid blob identity or too many reachable blobs"
            )
        self.reads += 1
        row = self.connection.execute(
            "SELECT CASE WHEN length(CAST(value AS BLOB))<=8388608 "
            "THEN CAST(value AS BLOB) END FROM cursorDiskKV WHERE key=?",
            (f"agentKv:blob:{blob_id.hex()}",),
        ).fetchone()
        if row is None or row[0] is None:
            raise _invalid("Grok Build: missing or oversized reachable blob")
        data = bytes(row[0])
        self._spend(data)

        if hashlib.sha256(data).digest() != blob_id:
            raise _invalid("Grok Build: reachable blob digest mismatch")
        return data

    def root(self, blob_id: bytes) -> _ProtoRoot:
        data = self.blob(blob_id)
        try:
            _inspect(data, (21,), [_FIELD_BUDGET])
        except _HardError:
            raise _invalid(
                "Grok Build: invalid root or protobuf field limit exceeded"
            ) from None
        return _decode_root(data)


# ---------------------------------------------------------------------------
# Message accumulation (cursor.rs::Messages, cursor/grok.rs::Messages)


class _Accumulator:
    def __init__(self, provider: str, session: str) -> None:
        self.provider = provider
        self.session = session
        self.items: list[Message | ToolCall | ToolResult] = []
        self.occurrences: dict[str, int] = {}
        self.retained = 0
        self.working_directory: str | None = None

    def push_entries(
        self,
        message: _NativeMessage,
        entries: list[_Entry],
        *,
        hidden: bool,
        created_at: int | None,
    ) -> None:
        if self.working_directory is None and message.role == "user":
            self.working_directory = _working_directory(message)
        for entry in entries:
            projection = "" if hidden else entry.projection
            if not entry.canonical.strip():
                continue
            self.retained += (
                len(entry.canonical.encode())
                + len(projection.encode())
                + (256 if entry.call is not None or entry.result is not None else 0)
                + 512
            )
            if self.retained > _RETAINED_LIMIT or len(self.items) == _MAX_MESSAGES:
                raise _invalid("normalized history exceeds the retained replay limit")
            fingerprint = stable_id("turn", [entry.role, entry.canonical])
            occurrence = self.occurrences.get(fingerprint, 0)
            self.occurrences[fingerprint] = occurrence + 1
            self.items.append(
                Message(
                    id=stable_id(
                        "message",
                        [
                            self.provider,
                            self.session,
                            fingerprint,
                            str(occurrence),
                        ],
                    ),
                    role=entry.role,
                    text=entry.canonical,
                    dialogue_text=projection,
                    at=created_at,
                    tool_calls=[entry.call] if entry.call is not None else [],
                    tool_results=[entry.result] if entry.result is not None else [],
                )
            )


def _first_user_title(items: list[Message | ToolCall | ToolResult]) -> str | None:
    for item in items:
        if isinstance(item, Message) and item.role == "user":
            title = dialogue.title(item.dialogue_text or "")
            if title is not None:
                return title
    return None


# ---------------------------------------------------------------------------
# Cursor Agent layout (cursor.rs::parse_agent)


def _parse_agent(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    path = located.path
    store = _AgentStore(path)
    try:
        metadata = store.metadata()
        if located.session != metadata["agent_id"]:
            raise _invalid(
                "Cursor Agent: source and native session identities disagree"
            )
        try:
            root_id = bytes.fromhex(metadata["latest_root_blob_id"])
        except ValueError:
            raise _invalid("Cursor Agent: invalid root identity") from None
        if root_id:
            root = _ProtoRoot(store.protobuf_fields(root_id, (21,)))
        else:
            root = _ProtoRoot([])
        if root.turns and not root.messages and not root.archives:
            raise _invalid(
                "Cursor Agent: native turns have no reachable transcript history"
            )
        recorded = _recorded_current(store, root)
        scope = _session_scope(path, metadata["agent_id"])
        child = "subagent" in metadata
        accumulator = _Accumulator(CURSOR, scope)
        turns_recorded = bool(root.turns)
        for archive_id in root.archives:
            archive = store.protobuf_fields(archive_id, ())
            for message_id in _bytes_list(archive, 1):
                message = _decode_message(store.blob(message_id))
                _push_agent(
                    accumulator,
                    message,
                    recorded,
                    child,
                    origin="archive",
                    turns_recorded=turns_recorded,
                )
        for message_id in root.messages:
            message = _decode_message(store.blob(message_id))
            _push_agent(
                accumulator,
                message,
                recorded,
                child,
                origin="current",
                turns_recorded=turns_recorded,
            )
    finally:
        store.close()
    created_at: int
    if root.started_at is not None:
        started = _proto_timestamp(root.started_at)
        assert started is not None
        created_at = started
    else:
        created_at = metadata["created_at"]
    message_times = [
        item.at
        for item in accumulator.items
        if isinstance(item, Message) and item.at is not None
    ]
    if message_times:
        updated_at = max(message_times)
    else:
        modified = _modified_ms(path)
        updated_at = max(modified, created_at) if modified is not None else created_at
    project = _unique(
        found for uri in root.workspaces if (found := _file_uri_path(uri)) is not None
    )
    if project is None:
        project = accumulator.working_directory
    repository = _unique(p for p in root.repositories if p.strip())
    title = dialogue.title(metadata["name"])
    if title == "New Agent":
        title = None
    if title is None:
        title = _first_user_title(accumulator.items)
    subagent = None
    if child:
        info = metadata["subagent"]
        parent_scope = _session_scope(path, info["parentAgentId"].strip())
        subagent = SubagentInfo(
            parent=stable_id("session", [CURSOR, parent_scope]),
            label=_label(metadata["name"]),
            role=_label(info["type"]),
            spawn_call_id=info["toolCallId"].strip(),
        )
    chat = Chat(
        id=stable_id("session", [CURSOR, scope]),
        title=title,
        project=project,
        repository=repository,
        started_at=created_at,
        updated_at=updated_at,
        subagent=subagent,
        messages=accumulator.items,
    )
    return chat, ReadDiagnostics()


def _push_agent(
    accumulator: _Accumulator,
    message: _NativeMessage,
    recorded: _Recorded,
    child: bool,
    *,
    origin: str,
    turns_recorded: bool,
) -> None:
    evidence: tuple[bool, int | None] | None = None
    if origin == "current":
        queue = recorded.dialogue.get(_evidence_key(message.role, _spoken(message)))
        if queue:
            evidence = queue.popleft()
    hidden = (
        child
        or message.is_summary
        or (evidence is not None and not evidence[0])
        or (
            turns_recorded
            and origin == "current"
            and message.role == "user"
            and evidence is None
        )
    )
    entries = _entries(message)
    if origin == "current":
        for entry in entries:
            recorded.apply(entry)
    accumulator.push_entries(
        message,
        entries,
        hidden=hidden,
        created_at=evidence[1] if evidence is not None else None,
    )


# ---------------------------------------------------------------------------
# Cursor IDE layout (cursor/ide.rs, cursor/ide/store.rs,
# cursor/ide/models.rs, cursor/ide/history.rs, cursor/ide/workspace.rs)

_IDE_VERSIONS = (6, 9, 10, 11, 18)


class _IdeStore:
    def __init__(self, path: Path) -> None:
        self.connection = sqlite_read_only(path)
        version = self.connection.execute("PRAGMA user_version").fetchone()[0]
        if version != 1:
            self.connection.close()
            raise _invalid("Cursor IDE: unsupported native database version")
        self.remaining = _STORE_BUDGET

    def close(self) -> None:
        self.connection.close()

    def json(self, key: str) -> Any:
        row = self.connection.execute(
            "SELECT typeof(value), CAST(value AS BLOB) FROM cursorDiskKV WHERE key=?",
            (key,),
        ).fetchone()
        if row is None or row[1] is None:
            raise _invalid(
                "Cursor IDE: missing, oversized or non-TEXT reachable record"
            )
        typeof, raw = row[0], bytes(row[1])
        if len(raw) > _BLOB_BYTES:
            raise _invalid("Cursor IDE: oversized reachable record")
        if len(raw) > self.remaining:
            raise _invalid(
                "Cursor IDE: reachable history exceeds the 64 MiB read budget"
            )
        if typeof != "text":
            raise _invalid("Cursor IDE: non-TEXT reachable record")
        self.remaining -= len(raw)
        return _parse_json(raw)

    def sessions(self) -> list[str]:
        rows = self.connection.execute(
            "SELECT CASE WHEN length(CAST(key AS BLOB))<=1024 THEN key END "
            "FROM cursorDiskKV WHERE key>='composerData:' AND key<'composerData;' "
            "AND value IS NOT NULL ORDER BY key LIMIT 65537"
        ).fetchall()
        sessions: list[str] = []
        total = 0
        for (key,) in rows:
            if key is None:
                raise _invalid("Cursor IDE: invalid or oversized composer identity")
            session = key[len("composerData:") :]
            if not session.strip() or len(sessions) == 65_536:
                raise _invalid("Cursor IDE: invalid identity or too many composers")
            total += len(key.encode()) + 32
            if total > _BLOB_BYTES:
                raise _invalid(
                    "Cursor IDE: composer identities exceed the discovery limit"
                )
            sessions.append(session)
        return sessions


class _Header:
    def __init__(self, record: dict[str, Any]) -> None:
        self.bubble_id = _req_str(record, "bubbleId", "composer header")
        kind = record.get("type", _ABSENT)
        if not _is_int(kind):
            raise _invalid("composer header field type is not an integer")
        self.kind: int = kind  # type: ignore[assignment]
        self.created_at = _opt_str(record, "createdAt", "composer header")
        self.is_display_only = _def_bool(record, "isDisplayOnly", "composer header")


def _decode_header(value: Any) -> _Header:
    return _Header(_req_dict(value, "composer header"))


class _Tool:
    def __init__(self, record: dict[str, Any]) -> None:
        self.id = _opt_int(record, "tool", "toolFormerData")
        self.name = _opt_str(record, "name", "toolFormerData")
        self.tool_call_id = _opt_str(record, "toolCallId", "toolFormerData")
        self.status = _opt_str(record, "status", "toolFormerData")
        # serde Option<Value>: an explicit JSON null is None, as is absence.
        self.params = record.get("params")
        self.result = record.get("result")
        self.error = record.get("error")


class _Bubble:
    def __init__(self, record: dict[str, Any]) -> None:
        self.id = _req_str(record, "bubbleId", "bubble")
        kind = record.get("type", _ABSENT)
        if not _is_int(kind):
            raise _invalid("bubble field type is not an integer")
        self.kind: int = kind  # type: ignore[assignment]
        text = record.get("text", "")
        if not isinstance(text, str):
            raise _invalid("bubble field text is not a string")
        self.text = text
        self.created_at = _opt_str(record, "createdAt", "bubble")
        self.started_at_ms = _opt_int(record, "startedAtMs", "bubble")
        self.completed_at_ms = _opt_int(record, "completedAtMs", "bubble")
        self.is_display_only = _def_bool(record, "isDisplayOnly", "bubble")
        self.is_simulated_msg = _def_bool(record, "isSimulatedMsg", "bubble")
        self.simulated_msg_reason = _opt_int(record, "simulatedMsgReason", "bubble")
        simulated = record.get("simulatedMessageMetadata")
        self.simulated_suppress = False
        if simulated is not None:
            simulated = _req_dict(simulated, "simulatedMessageMetadata")
            self.simulated_suppress = _def_bool(
                simulated, "suppressUiDisplay", "simulatedMessageMetadata"
            )
        self.is_placeholder = _def_bool(record, "isPlaceholder", "bubble")
        self.status: tuple[str, Any] | None = None
        status = record.get("serviceStatusUpdate")
        if isinstance(status, str):
            self.status = ("json", status)
        elif status is not None:
            status = _req_dict(status, "serviceStatusUpdate")
            message = status.get("message", "")
            if not isinstance(message, str):
                raise _invalid("serviceStatusUpdate field message is not a string")
            self.status = ("object", message)
        self.notification: tuple[str, str | None] | None = None
        notification = record.get("eventNotification")
        if notification is not None:
            notification = _req_dict(notification, "eventNotification")
            self.notification = (
                _req_str(notification, "headline", "eventNotification"),
                _opt_str(notification, "detail", "eventNotification"),
            )
        self.capability_type = _opt_int(record, "capabilityType", "bubble")
        self.thinking: str | None = None
        thinking = record.get("thinking")
        if thinking is not None:
            thinking = _req_dict(thinking, "thinking")
            self.thinking = _req_str(thinking, "text", "thinking")
        self.tool: _Tool | None = None
        tool = record.get("toolFormerData")
        if tool is not None:
            self.tool = _Tool(_req_dict(tool, "toolFormerData"))
        self.sent_by_agent_id = _opt_str(record, "sentByAgentId", "bubble")
        self.model_name: str | None = None
        model = record.get("modelInfo")
        if model is not None:
            model = _req_dict(model, "modelInfo")
            self.model_name = _opt_str(model, "modelName", "modelInfo")


class _IdeRoot:
    def __init__(self, record: dict[str, Any]) -> None:
        self.version = _saved_version(record)
        self.composer_id = _req_str(record, "composerId", "composer root")
        headers = record.get("fullConversationHeadersOnly", [])
        if not isinstance(headers, list):
            raise _invalid("composer root headers are not a list")
        self.headers = [_decode_header(header) for header in headers]
        self.header_log: tuple[int, int] | None = None
        log = record.get("headerLog")
        if log is not None:
            log = _req_dict(log, "headerLog")
            chunk_count = log.get("chunkCount", 0)
            count = log.get("count", 0)
            if (
                not _is_int(chunk_count)
                or not _is_int(count)
                or chunk_count < 0
                or count < 0
            ):
                raise _invalid("headerLog counts are not unsigned integers")
            self.header_log = (chunk_count, count)  # type: ignore[assignment]
        self.name = _opt_str(record, "name", "composer root")
        self.created_at = _opt_int(record, "createdAt", "composer root")
        self.last_updated_at = _opt_int(record, "lastUpdatedAt", "composer root")
        self.workspace_uri: tuple[str, str, str | None] | None = None
        workspace = record.get("workspaceIdentifier")
        if workspace is not None:
            workspace = _req_dict(workspace, "workspaceIdentifier")
            uri = workspace.get("uri")
            if uri is not None:
                uri = _req_dict(uri, "workspaceIdentifier.uri")
                self.workspace_uri = (
                    _req_str(uri, "scheme", "workspace uri"),
                    _req_str(uri, "path", "workspace uri"),
                    _opt_str(uri, "authority", "workspace uri"),
                )
        repos = record.get("trackedGitRepos", [])
        if not isinstance(repos, list):
            raise _invalid("composer root trackedGitRepos is not a list")
        self.tracked_repos = [
            _req_str(_req_dict(repo, "trackedGitRepos"), "repoPath", "trackedGitRepos")
            for repo in repos
        ]
        self.conversation_state = _opt_str(record, "conversationState", "composer root")
        self.subagent: str | None = None
        subagent = record.get("subagentInfo")
        if subagent is not None:
            subagent = _req_dict(subagent, "subagentInfo")
            self.subagent = _req_str(subagent, "parentComposerId", "subagentInfo")


def _saved_version(record: Any) -> int:
    record = _req_dict(record, "composer record")
    version = record.get("_v", _ABSENT)
    if not _is_int(version) or version < 0 or version >= 2**32:
        raise _invalid("composer record field _v is not an unsigned integer")
    return version  # type: ignore[return-value]


def _ide_timestamp(value: int | None) -> int | None:
    if value is not None and value < 0:
        raise _invalid("Cursor IDE: invalid native timestamp")
    return value


def _ide_state(root: _IdeRoot) -> _ProtoRoot:
    value = root.conversation_state
    if value is None:
        return _ProtoRoot([])
    if value.startswith("~"):
        import binascii

        try:
            raw = base64.b64decode(value[1:], validate=True)
        except (ValueError, binascii.Error):
            raise _invalid("Cursor IDE: invalid native state encoding") from None
    else:
        try:
            raw = bytes.fromhex(value)
        except ValueError:
            raise _invalid("Cursor IDE: invalid native state encoding") from None
    if len(raw) > _BLOB_BYTES:
        raise _invalid("Cursor IDE: oversized native state")
    _inspect(raw, (21,), [_FIELD_BUDGET])
    try:
        return _decode_root(raw)
    except _HardError:
        raise _invalid("Cursor IDE: invalid native state protobuf") from None


def _model_requested(name: str | None) -> str | None:
    if name is None:
        return None
    if (
        not name.strip()
        or len(name.encode()) > 4096
        or name == "<synthetic>"
        or any(_is_control(char) for char in name)
    ):
        return None
    return name


def _recorded_time(bubble: _Bubble, header: _Header) -> int | None:
    text = bubble.created_at if bubble.created_at is not None else header.created_at
    if text:
        parsed = parse_rfc3339_ms(text)
        if parsed is None:
            raise _invalid("Cursor IDE: invalid native ISO timestamp")
        return _ide_timestamp(parsed)
    return _ide_timestamp(
        bubble.started_at_ms
        if bubble.started_at_ms is not None
        else bubble.completed_at_ms
    )


def _payload(value: Any) -> Any:
    if isinstance(value, str):

        def _constant(constant: str) -> Any:
            raise ValueError(constant)

        try:
            return json.loads(value, parse_constant=_constant)
        except ValueError:
            return value
    return value


def _shown(value: Any) -> str:
    if isinstance(value, str):
        return value
    return compact_json(value)


class _IdePart:
    def __init__(
        self,
        suffix: str | None,
        role: Role,
        canonical: str,
        projection: str,
        call: ToolCallActivity | None = None,
        result: ToolResultActivity | None = None,
        model_requested: str | None = None,
    ) -> None:
        self.suffix = suffix
        self.role = role
        self.canonical = canonical
        self.projection = projection
        self.call = call
        self.result = result
        self.model_requested = model_requested


def _bubble_parts(bubble: _Bubble, child: bool) -> list[_IdePart]:
    role: Role
    if bubble.kind == 1:
        role = "user"
    elif bubble.kind == 2:
        role = "assistant"
    else:
        raise _invalid(
            f"Cursor IDE: bubble kind cursor-message-type-{bubble.kind} "
            "is outside the SDK roles"
        )
    tool = bubble.tool
    if tool is not None and (
        tool.id is None
        and tool.name is None
        and tool.params is None
        and tool.result is None
    ):
        tool = None
    parts: list[_IdePart] = []
    if bubble.thinking is not None and bubble.thinking.strip():
        parts.append(
            _IdePart("thinking", "assistant", f"[Thinking] {bubble.thinking}", "")
        )
    canonical = bubble.text
    projection = _projection(role, bubble.text)
    if (
        child
        or bubble.is_display_only
        or bubble.is_simulated_msg
        or (
            bubble.simulated_msg_reason is not None and bubble.simulated_msg_reason != 0
        )
        or bubble.simulated_suppress
        or bubble.is_placeholder
        or bubble.status is not None
        or bubble.notification is not None
        or bubble.capability_type is not None
        or tool is not None
        or bubble.sent_by_agent_id is not None
    ):
        projection = ""
    if bubble.status is not None:
        kind, payload = bubble.status
        if kind == "object":
            message = payload
        else:
            record = _req_dict(_parse_json(payload.encode()), "service status")
            message = record.get("message", "")
            if not isinstance(message, str):
                raise _invalid("service status field message is not a string")
        canonical += f"\nStatus: {message}"
    if bubble.notification is not None:
        headline, detail = bubble.notification
        canonical += f"\nNotification: {headline}"
        if detail is not None:
            canonical += f"\n{detail}"
    parts.append(
        _IdePart(
            None,
            role,
            canonical,
            projection,
            model_requested=_model_requested(bubble.model_name)
            if bubble.kind == 1
            else None,
        )
    )
    if tool is not None:
        parts.extend(_tool_parts(bubble, tool))
    return parts


def _tool_parts(bubble: _Bubble, tool: _Tool) -> list[_IdePart]:
    name = tool.name
    if name is None and tool.id is not None:
        name = f"tool {tool.id}"
    call_text = f"Tool: {name if name is not None else 'unknown'}"
    if tool.params is not None:
        call_text += f"\n{_shown(tool.params)}"
    input_value = _payload(tool.params) if tool.params is not None else None
    execution = _boundaries(tool.status, bubble.started_at_ms, bubble.completed_at_ms)
    call_id = _label(tool.tool_call_id)
    parts = [
        _IdePart(
            "tool",
            "assistant",
            call_text,
            "",
            call=ToolCallActivity(
                name=_label(name),
                call_id=call_id,
                input=input_value,
                execution=execution,
            ),
        )
    ]
    failed = {"completed": False, "error": True}.get(tool.status or "")
    output = tool.result if tool.result is not None else tool.error
    if output is not None:
        parts.append(
            _IdePart(
                "result",
                "tool",
                _shown(output),
                "",
                result=ToolResultActivity(
                    call_id=call_id, is_error=failed, execution=execution
                ),
            )
        )
    return parts


def _ide_headers(store: _IdeStore, root: _IdeRoot, composer_id: str) -> list[_Header]:
    log = root.header_log
    if log is None or root.headers or log[0] == 0:
        return []
    chunk_count, count = log
    if chunk_count > 4096:
        raise _invalid("Cursor IDE: too many header chunks")
    headers: list[_Header] = []
    for chunk in range(chunk_count):
        part = store.json(f"composerConvHeaders:{composer_id}:{chunk:06d}")
        if not isinstance(part, list):
            raise _invalid("Cursor IDE: header chunk is not a list")
        headers.extend(_decode_header(header) for header in part)
    if len(headers) != count:
        raise _invalid("Cursor IDE: header chunks disagree with the header log")
    return headers


def _ide_history(
    store: _IdeStore, root: _IdeRoot, composer_id: str
) -> list[Message | ToolCall | ToolResult]:
    chunked = _ide_headers(store, root, composer_id)
    listed = chunked if chunked else root.headers
    seen: set[str] = set()
    messages: list[Message | ToolCall | ToolResult] = []
    retained = 0
    requested: str | None = None
    for header in listed:
        if not header.bubble_id.strip() or header.bubble_id in seen:
            raise _invalid("Cursor IDE: invalid or duplicate reachable bubble identity")
        seen.add(header.bubble_id)
        if header.is_display_only:
            continue
        bubble = _Bubble(
            _req_dict(
                store.json(f"bubbleId:{composer_id}:{header.bubble_id}"), "bubble"
            )
        )
        if bubble.id != header.bubble_id or bubble.kind != header.kind:
            raise _invalid("Cursor IDE: bubble and header identities or types disagree")
        if bubble.is_display_only:
            continue
        created_at = _recorded_time(bubble, header)
        if bubble.kind == 1:
            requested = _model_requested(bubble.model_name)
        for part in _bubble_parts(bubble, root.subagent is not None):
            model_requested = part.model_requested
            if part.role == "assistant":
                model_requested = requested
            if not part.canonical.strip():
                continue
            retained += (
                len(part.canonical.encode())
                + len(part.projection.encode())
                + (256 if part.call is not None or part.result is not None else 0)
                + 512
            )
            if retained > _RETAINED_LIMIT or len(messages) == _MAX_MESSAGES:
                raise _invalid(
                    "Cursor IDE: normalized history exceeds the retained replay limit"
                )
            identity = [CURSOR, "ide", composer_id, bubble.id]
            if part.suffix is not None:
                identity.append(part.suffix)
            messages.append(
                Message(
                    id=stable_id("message", identity),
                    role=part.role,
                    text=part.canonical,
                    dialogue_text=part.projection,
                    at=created_at,
                    model_requested=model_requested,
                    tool_calls=[part.call] if part.call is not None else [],
                    tool_results=[part.result] if part.result is not None else [],
                )
            )
    return messages


def _ide_project(root: _IdeRoot, state: _ProtoRoot) -> str | None:
    paths: list[str] = []
    if root.workspace_uri is not None:
        scheme, path, authority = root.workspace_uri
        if scheme != "file" or (
            authority is not None and authority not in ("", "localhost")
        ):
            return None
        uri_path = _uri_path(path)
        if uri_path is None:
            return None
        paths.append(uri_path)
    for uri in state.workspaces:
        file_path = _file_uri_path(uri)
        if file_path is None:
            return None
        paths.append(file_path)
    return _unique(iter(paths))


def _ide_repository(root: _IdeRoot, state: _ProtoRoot) -> str | None:
    paths = [*root.tracked_repos, *state.repositories]
    if any(not (path.startswith("/") or _is_drive_path(path)) for path in paths):
        return None
    return _unique(iter(paths))


def _workspace_folder(store_path: Path, composer: str) -> str | None:
    workspaces = store_path.parent.parent / "workspaceStorage"
    try:
        entries = sorted(workspaces.iterdir())[:4096]
    except OSError:
        return None
    found: set[str] = set()
    for entry in entries:
        if _lists_composer(entry / "state.vscdb", composer):
            folder = _named_folder(entry / "workspace.json")
            if folder is not None:
                found.add(folder)
    if len(found) == 1:
        return found.pop()
    return None


def _lists_composer(database: Path, composer: str) -> bool:
    if not database.is_file():
        return False
    try:
        connection = sqlite_read_only(database)
    except Exception:
        return False
    try:
        row = connection.execute(
            "SELECT CASE WHEN length(CAST(value AS BLOB))<=8388608 "
            "THEN CAST(value AS TEXT) END FROM ItemTable "
            "WHERE key='composer.composerData'"
        ).fetchone()
    except sqlite3.Error:
        return False
    finally:
        connection.close()
    if row is None or row[0] is None:
        return False
    try:
        record = json.loads(row[0])
    except ValueError:
        return False
    if not isinstance(record, dict):
        return False
    composers = record.get("allComposers", [])
    if not isinstance(composers, list):
        return False
    return any(
        isinstance(item, dict) and item.get("composerId") == composer
        for item in composers
    )


def _named_folder(file: Path) -> str | None:
    try:
        if file.stat().st_size > 64 * 1024:
            return None
        record = json.loads(file.read_bytes())
    except (OSError, ValueError):
        return None
    if not isinstance(record, dict):
        return None
    folder = record.get("folder")
    if not isinstance(folder, str):
        return None
    return _file_uri_path(folder)


def _parse_ide(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    path = located.path
    session = located.session or ""
    composer_id = session[len("ide:") :] if session.startswith("ide:") else ""
    if not composer_id.strip():
        raise _invalid("Cursor IDE: invalid logical source identity")
    store = _IdeStore(path)
    try:
        key = f"composerData:{composer_id}"
        version = _saved_version(store.json(key))
        if version not in _IDE_VERSIONS:
            return None, ReadDiagnostics(
                malformed_records=0,
                first_record_issue={
                    "provider": CURSOR,
                    "source": str(path),
                    "line": 0,
                    "column": 0,
                    "category": "unsupported-format",
                },
            )
        root = _IdeRoot(_req_dict(store.json(key), "composer root"))
        if root.composer_id != composer_id:
            raise _invalid("Cursor IDE: mismatched composer identity")
        if root.subagent is not None and not root.subagent.strip():
            raise _invalid("Cursor IDE: invalid native subagent metadata")
        state = _ide_state(root)
        messages = _ide_history(store, root, composer_id)
    finally:
        store.close()
    if not messages:
        return None, ReadDiagnostics()
    created_at = _ide_timestamp(root.created_at)
    if created_at is None:
        created_at = _proto_timestamp(state.started_at)
    updated_at = _ide_timestamp(root.last_updated_at)
    if updated_at is None:
        times = [
            item.at
            for item in messages
            if isinstance(item, Message) and item.at is not None
        ]
        updated_at = max(times) if times else created_at
    project = _ide_project(root, state)
    if project is None:
        project = _workspace_folder(path, composer_id)
    title = dialogue.title(root.name) if root.name else None
    if title is None:
        title = _first_user_title(messages)
    chat = Chat(
        id=stable_id("session", [CURSOR, "ide", composer_id]),
        title=title,
        project=project,
        repository=_ide_repository(root, state),
        started_at=created_at,
        updated_at=updated_at,
        messages=messages,
    )
    return chat, ReadDiagnostics()


# ---------------------------------------------------------------------------
# Grok Build layout (cursor/grok.rs, cursor/grok/models.rs)


def _grok_meta(path: Path, session: str) -> dict[str, Any]:
    meta_path = path.with_name("meta.json")
    try:
        if meta_path.stat().st_size > 1024 * 1024:
            return {}
        record = _parse_json(meta_path.read_bytes())
    except (OSError, _HardError):
        return {}
    if not isinstance(record, dict):
        return {}
    session_id = record.get("sessionId")
    title = record.get("title")
    updated = record.get("updatedAtMs")
    workspaces = record.get("workspacePaths")
    if session_id is not None and not isinstance(session_id, str):
        return {}
    if title is not None and not isinstance(title, str):
        return {}
    if updated is not None and not _is_int(updated):
        return {}
    if workspaces is not None and (
        not isinstance(workspaces, list)
        or any(not isinstance(item, str) for item in workspaces)
    ):
        return {}
    if session_id is not None and session_id != session:
        return {}
    return {
        "title": title,
        "updated_at_ms": updated,
        "workspace_paths": workspaces,
    }


def _parse_grok(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    path = located.path
    store = _GrokStore(path)
    try:
        manifest = store.manifest()
        session = manifest["session_id"]
        if located.session != session:
            raise _invalid("Grok Build: source and native session identities disagree")
        hex_id = manifest["latest_root_blob_id_hex"]
        trimmed = hex_id.strip() if hex_id is not None else None
        if not trimmed:
            root = _ProtoRoot([])
        else:
            try:
                root_id = bytes.fromhex(trimmed)
            except ValueError:
                raise _invalid("Grok Build: invalid root identity") from None
            root = store.root(root_id)
        accumulator = _Accumulator(GROK, session)
        for message_id in root.messages:
            message = _decode_message(store.blob(message_id))
            accumulator.push_entries(
                message,
                _entries(message),
                hidden=message.is_summary,
                created_at=None,
            )
    finally:
        store.close()
    meta = _grok_meta(path, session)
    created_at = manifest["created_at_ms"]
    updated = meta.get("updated_at_ms")
    if updated is not None and updated < 0:
        updated = None
    if updated is None:
        updated = _modified_ms(path)
    updated_at = max(updated, created_at) if updated is not None else created_at
    project = _unique(
        file_path
        for uri in root.workspaces
        if (file_path := _file_uri_path(uri)) is not None
    )
    if project is None:
        project = _unique(
            item for item in (meta.get("workspace_paths") or []) if item.strip()
        )
    if project is None:
        project = accumulator.working_directory
    title = dialogue.title(meta["title"]) if meta.get("title") else None
    if title is None:
        title = _first_user_title(accumulator.items)
    chat = Chat(
        id=stable_id("session", [GROK, session]),
        title=title,
        project=project,
        repository=None,
        started_at=created_at,
        updated_at=updated_at,
        messages=accumulator.items,
    )
    return chat, ReadDiagnostics()


# ---------------------------------------------------------------------------
# Discovery (discovery.rs physical accept + per-layout session expansion)


def _accept(path: Path, explicit: bool) -> bool:
    if path.name in ("store.db", "state.vscdb", "session.sqlite"):
        return True
    return explicit and path.suffix.lower() in (".db", ".sqlite")


def _enumerate(roots: tuple[Path, ...]) -> Iterator[Located | SourceProblem]:
    for item in walk_roots(roots, _accept):
        if isinstance(item, SourceProblem):
            yield item
            continue
        layout = _format(item)
        if layout == "workspace":
            continue
        stamp = stamp_session_store(item)
        if layout == "agent":
            store = _AgentStore(item)
            try:
                metadata = store.metadata()
            finally:
                store.close()
            session = metadata["agent_id"]
            yield Located(
                source=stamp.source(connector_source_key(item, session)),
                path=item,
                session=session,
                stamp=stamp,
                extra={"format": "agent"},
            )
        elif layout == "grok":
            store = _GrokStore(item)
            try:
                manifest = store.manifest()
            finally:
                store.close()
            session = manifest["session_id"]
            folded = fold_dependencies(
                stamp,
                (Dependency(path=item.with_name("meta.json"), optional=True),),
            )
            yield Located(
                source=folded.source(connector_source_key(item, session)),
                path=item,
                session=session,
                stamp=folded,
                extra={"format": "grok"},
            )
        else:
            store = _IdeStore(item)
            try:
                sessions = store.sessions()
            finally:
                store.close()
            for found in sessions:
                session = f"ide:{found}"
                yield Located(
                    source=stamp.source(connector_source_key(item, session)),
                    path=item,
                    session=session,
                    stamp=stamp,
                    extra={"format": "ide"},
                )


def discover(roots: tuple[Path, ...]) -> tuple[list[Source], bool]:
    return discover_from(_enumerate, roots)


def _parse(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    layout = located.extra.get("format")
    if layout == "agent":
        return _parse_agent(located)
    if layout == "grok":
        return _parse_grok(located)
    return _parse_ide(located)


def read(
    roots: tuple[Path, ...], source: Source
) -> tuple[Source, Chat | None, ReadDiagnostics]:
    return read_stable(_enumerate, _parse, roots, source)


def main() -> None:
    serve(discover, read, read_batch=True, read_current=True)


register(
    "grok",
    module="mash.connectors.grok",
    rust_provider="cursor",
)
register(
    "grok-build",
    module="mash.connectors.grok",
    rust_provider="grok",
)


if __name__ == "__main__":
    main()

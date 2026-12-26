"""Grok ide history layer split from grok for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

import json
import sqlite3
from pathlib import Path

from mash.connector import (
    Chat,
    Message,
    ReadDiagnostics,
    Role,
    ToolCall,
    ToolCallActivity,
    ToolResult,
    ToolResultActivity,
)
from mash.connector.foundation import (
    stable_id,
)
from mash.connectors import dialogue
from mash.connectors.common import (
    Located,
    sqlite_read_only,
)

from .grok_agent import (
    _MAX_MESSAGES,
    _RETAINED_LIMIT,
    CURSOR,
    _first_user_title,
)
from .grok_decode import (
    _projection,
)
from .grok_fields import (
    _file_uri_path,
    _invalid,
    _is_drive_path,
    _label,
    _parse_json,
    _req_dict,
    _unique,
    _uri_path,
)
from .grok_ide import (
    _Bubble,
    _decode_header,
    _Header,
    _ide_state,
    _ide_timestamp,
    _IdeRoot,
    _IdeStore,
    _model_requested,
    _payload,
    _recorded_time,
    _saved_version,
    _shown,
    _Tool,
)
from .grok_proto import (
    _proto_timestamp,
    _ProtoRoot,
)
from .grok_recorded import _boundaries

_IDE_VERSIONS = (6, 9, 10, 11, 18)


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

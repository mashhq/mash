"""Grok ide layer split from grok for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

import base64
import json
from pathlib import Path
from typing import Any

from mash.connectors.common import (
    compact_json,
    parse_rfc3339_ms,
    sqlite_read_only,
)

from .grok_fields import (
    _ABSENT,
    _def_bool,
    _HardError,
    _invalid,
    _is_control,
    _is_int,
    _opt_int,
    _opt_str,
    _parse_json,
    _req_dict,
    _req_str,
)
from .grok_proto import (
    _decode_root,
    _inspect,
    _ProtoRoot,
)
from .grok_store import (
    _FIELD_BUDGET,
    _STORE_BUDGET,
)

_BLOB_BYTES = 8 * 1024 * 1024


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

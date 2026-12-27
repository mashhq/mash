"""Claude records layer split from claude for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

import json
import subprocess
from pathlib import Path
from typing import Any

from mash.connector import (
    Attachment,
    ToolCallActivity,
    ToolResultActivity,
)
from mash.connectors import dialogue
from mash.connectors.common import (
    parse_rfc3339_ms,
)

from .claude_content import (
    _ABSENT,
    _Content,
    _content_attachments,
    _content_tools,
    _decode_content,
    _HardError,
    _kind,
    _lenient_bool,
    _lenient_str,
    _opt_str,
    _projected,
    _Rejected,
    _req_bool,
)

_GIT_CACHE: dict[str, str | None] = {}

_INTERRUPTIONS = {
    "[Request interrupted by user]",
    "[Request interrupted by user for tool use]",
}

_ROLES = {"user", "assistant", "system", "developer", "tool"}

_SUBTYPES = {"compact_boundary", "stop_hook_summary"}

_TURN_ORIGINS = {
    "human",
    "task_notification",
    "peer",
    "scheduled",
    "sdk",
    "host_synthetic",
    "system",
}


class _Payload:
    def __init__(self, record: dict[str, Any]) -> None:
        self.model = _opt_str(record, "model")
        self.kind = _kind(record.get("type", _ABSENT))
        self.id = _opt_str(record, "id")
        self.session_id = _opt_str(record, "session_id")
        self.role = _opt_str(record, "role")
        self.name = _opt_str(record, "name")
        content = record.get("content")
        self.content = _decode_content(content) if content is not None else None
        item = record.get("item")
        if item is not None:
            self._completed_item(item)
        self.cwd = _opt_str(record, "cwd")
        git = record.get("git")
        self.repository_url: str | None = None
        if git is not None:
            if not isinstance(git, dict):
                raise _Rejected("git metadata is not an object")
            self.repository_url = _opt_str(git, "repository_url")

    @staticmethod
    def _completed_item(item: Any) -> None:
        if not isinstance(item, dict):
            raise _Rejected("completed item is not an object")
        tag = item.get("type")
        if tag in ("userMessage", "agentMessage"):
            content = item.get("content")
            if not isinstance(item.get("id"), str) or not isinstance(content, list):
                raise _Rejected("completed item is incomplete")
            for part in content:
                if not isinstance(part, dict) or not isinstance(part.get("type"), str):
                    raise _Rejected("completed item part is malformed")


def _origin_kind(value: Any) -> str | None:
    """The record's origin as (recognised, kind): json/origin.rs::Origin."""

    if not isinstance(value, dict):
        return None
    kind = value.get("kind")
    if kind is None:
        return "known-none"
    if not isinstance(kind, str):
        return None
    return {
        "human": "human",
        "task-notification": "task-notification",
        "peer": "peer",
        "coordinator": "coordinator",
    }.get(kind, "other")


class _Record:
    def __init__(self, record: dict[str, Any]) -> None:
        self.kind = _kind(record.get("type", _ABSENT))
        self.uuid = _opt_str(record, "uuid")
        self.timestamp = _opt_str(record, "timestamp")
        self.session_id = _opt_str(record, "sessionId")
        self.agent_id = _opt_str(record, "agentId")
        self.is_sidechain = _lenient_bool(record, "isSidechain")
        parent = record.get("parentUuid", _ABSENT)
        if parent is _ABSENT:
            self.parent: tuple[str, str | None] = ("missing", None)
        elif parent is None:
            self.parent = ("root", None)
        elif isinstance(parent, str):
            self.parent = ("parent", parent)
        else:
            raise _Rejected("parentUuid is not a string")
        subtype = record.get("subtype")
        if subtype is not None and not isinstance(subtype, str):
            raise _Rejected("subtype is not a string")
        self.subtype = subtype if subtype in _SUBTYPES else None
        self.custom_title = _opt_str(record, "customTitle")
        self.logical_parent = _opt_str(record, "logicalParentUuid")
        self.preserved_tail: str | None = None
        compact = record.get("compactMetadata")
        if compact is not None:
            if not isinstance(compact, dict):
                raise _Rejected("compactMetadata is not an object")
            segment = compact.get("preservedSegment")
            if segment is not None:
                if not isinstance(segment, dict):
                    raise _Rejected("preservedSegment is not an object")
                tail = segment.get("tailUuid")
                if not isinstance(tail, str):
                    raise _Rejected("preservedSegment tailUuid is not a string")
                self.preserved_tail = tail
        message = record.get("message")
        self.message = (
            _Payload(_payload_record(message)) if message is not None else None
        )
        payload = record.get("payload")
        self.payload = (
            _Payload(_payload_record(payload)) if payload is not None else None
        )
        self.is_meta = _req_bool(record, "isMeta")
        self.is_compact_summary = _req_bool(record, "isCompactSummary")
        self.origin = _origin_kind(record.get("origin", _ABSENT))
        self.attachment = record.get("attachment")
        turn_origin = record.get("turnOrigin")
        self.turn_origin = (
            turn_origin
            if isinstance(turn_origin, str) and turn_origin in _TURN_ORIGINS
            else "other"
            if isinstance(turn_origin, str)
            else None
        )
        self.entrypoint = _lenient_str(record, "entrypoint")
        self.cwd = _opt_str(record, "cwd")
        git = record.get("git")
        self.repository_url: str | None = None
        if git is not None:
            if not isinstance(git, dict):
                raise _Rejected("git metadata is not an object")
            self.repository_url = _opt_str(git, "repository_url")

    # -- json/origin.rs -----------------------------------------------------

    def injected(self) -> bool:
        return (
            self.is_meta
            or self.is_compact_summary
            or self.origin == "task-notification"
        )

    def queued_by_person(self) -> _Content | None:
        if self.kind != "attachment" or not isinstance(self.attachment, dict):
            return None
        attachment = self.attachment
        if attachment.get("type") != "queued_command":
            return None
        prompt = attachment.get("prompt", _ABSENT)
        if prompt is _ABSENT:
            return None
        try:
            content = _decode_content(prompt)
        except _Rejected:
            return None
        origin = attachment.get("origin", _ABSENT)
        human = _origin_kind(origin) == "human"
        is_meta = attachment.get("isMeta")
        if is_meta is not None and type(is_meta) is not bool:
            return None
        if human and is_meta is not True:
            return content
        return None

    def says_person(self) -> bool:
        return self.origin == "human" or self.queued_by_person() is not None

    def in_subagent(self) -> bool:
        return self.is_sidechain is True

    def message_origin(self, content: str) -> str:
        if self.kind != "user":
            return "person"
        if self.is_compact_summary:
            return "harness"
        kind = self.origin
        if kind == "peer" or kind == "coordinator":
            return "agent"
        if kind == "task-notification":
            return "notification"
        if self.is_meta:
            return "harness"
        if kind == "human":
            return "person"
        turn = self.turn_origin
        if turn == "task_notification":
            return "notification"
        if turn == "peer":
            return "agent"
        if turn == "scheduled":
            return "schedule"
        if turn == "sdk":
            return "program"
        if turn in ("host_synthetic", "system"):
            return "harness"
        if content.strip() in _INTERRUPTIONS:
            return "harness"
        return "person"


def _payload_record(value: Any) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise _Rejected("payload is not an object")
    return value


def _decode_record(text: str) -> _Record:
    try:
        value = json.loads(
            text,
            parse_constant=lambda constant: (_ for _ in ()).throw(ValueError(constant)),
        )
    except (ValueError, RecursionError):
        raise _Rejected("invalid JSON") from None
    if not isinstance(value, dict):
        raise _Rejected("record is not an object")
    return _Record(value)


class _Extracted:
    def __init__(self) -> None:
        self.role: str = "user"
        self.content: str = ""
        self.dialogue_text: str | None = None
        self.created_at: int | None = None
        self.session_id: str | None = None
        self.source_id: str | None = None
        self.origin: str = "person"
        self.calls: list[ToolCallActivity] = []
        self.results: list[ToolResultActivity] = []
        self.attachments: list[Attachment] = []
        self.model_observed: str | None = None


def _model_name(value: str | None) -> str | None:
    """ModelAttribution's identity filter, as the other readers apply it."""

    if value is None:
        return None
    if (
        not value.strip()
        or len(value.encode()) > 4096
        or value == "<synthetic>"
        or any(ord(char) < 32 or 127 <= ord(char) <= 159 for char in value)
    ):
        return None
    return value


def _claude_message(raw: _Record) -> _Extracted | None:
    queued = raw.queued_by_person()
    if queued is not None:
        projected = _projected(queued)
        if projected is None:
            return None
        content, dialogue_text = projected
        extracted = _Extracted()
        extracted.role = "user"
        extracted.content = content
        extracted.dialogue_text = dialogue_text
        extracted.attachments = _content_attachments(queued)
        extracted.created_at = parse_rfc3339_ms(raw.timestamp)
        extracted.session_id = raw.session_id
        extracted.source_id = raw.uuid
        return extracted
    if raw.kind not in ("user", "assistant"):
        return None
    message = raw.message
    if message is None or message.content is None:
        return None
    projected = _projected(message.content)
    if projected is None:
        return None
    content, dialogue_text = projected
    if raw.injected():
        dialogue_text = ""
    extracted = _Extracted()
    extracted.content = content
    extracted.dialogue_text = dialogue_text
    extracted.origin = raw.message_origin(content)
    extracted.calls, extracted.results = _content_tools(message.content)
    extracted.attachments = _content_attachments(message.content)
    if raw.kind == "assistant":
        extracted.model_observed = _model_name(message.model)
    role = message.role if message.role is not None else raw.kind
    if role not in _ROLES:
        raise _HardError(f"payload role {role!r} is outside the SDK roles")
    extracted.role = role
    extracted.created_at = parse_rfc3339_ms(raw.timestamp)
    extracted.session_id = raw.session_id
    extracted.source_id = raw.uuid
    return extracted


def _clean_projection(extracted: _Extracted) -> None:
    projection = (
        extracted.dialogue_text
        if extracted.dialogue_text is not None
        else extracted.content
    )
    clean = dialogue.visible(extracted.role, projection)
    if clean != projection:
        extracted.dialogue_text = clean


def _folder(path: str) -> str:
    if path.startswith("\\\\?\\UNC\\"):
        return "\\\\" + path[len("\\\\?\\UNC\\") :]
    if path.startswith("\\\\?\\"):
        return path[len("\\\\?\\") :]
    return path


def _repository_origin(project: str) -> str | None:
    if project in _GIT_CACHE:
        return _GIT_CACHE[project]
    result: str | None = None
    if Path(project).is_absolute():
        try:
            output = subprocess.run(
                ["git", "-C", project, "config", "--get", "remote.origin.url"],
                capture_output=True,
                timeout=30,
                check=False,
            )
        except (OSError, subprocess.TimeoutExpired):
            output = None
        if output is not None and output.returncode == 0:
            try:
                url = output.stdout.decode("utf-8").strip()
            except UnicodeDecodeError:
                url = ""
            result = url or None
    _GIT_CACHE[project] = result
    return result

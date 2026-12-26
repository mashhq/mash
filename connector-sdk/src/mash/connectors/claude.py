"""Claude Code reader: native JSONL transcripts under `projects/`.

A faithful port of the Rust reader in `crates/mash-ingest/src/parsers.rs`
(`claude_message`), `parsers/fold.rs` (the one-pass fold), `json.rs` (the
record, payload and content models and their projection), `json/origin.rs`
and `json/queued.rs` (who a user record belongs to, and queued prompts),
`parsers/claude.rs` (native UUID ancestry: the identity pass, parent
resolution and session transitions), `parsers/claude/replay.rs`
(compaction replay), and `claude.rs` (reconciliation of duplicate copies
and branch ordering). A transcript's messages are re-identified from
their native UUIDs (`claude-message` identities), re-parented onto the
nearest retained ancestor, and ordered parents-first with timestamp and
identity tie-breaks, exactly as the Rust reader orders them.

The one divergence this connector was commissioned to close — a tool
call whose input is an explicit JSON null versus no input at all — is
fixed in the SDK: `ToolCallActivity.input_present` now carries the
distinction the Rust `opaque` deserialiser preserves, and this reader
sets it from the block's field presence.

Named approximations: attachments are not materialised (their
`[Attachment: …]` markers are part of the message content, as the Rust
reader renders them, and the parity record does not compare attachment
lists); a payload role outside the SDK's five literals (Rust
`Role::Other`) fails the read; message origins are computed for the
projection rules that depend on them but not emitted, as the SDK chat
record carries no per-message origin beyond the person's.
"""

from __future__ import annotations

import heapq
import json
import subprocess
from collections.abc import Iterator
from pathlib import Path
from typing import Any, cast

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
    Dependency,
    Located,
    compact_json,
    discover_from,
    fold_dependencies,
    parse_rfc3339_ms,
    read_stable,
    serde_json_error,
    stamp_plain_file,
)
from mash.connectors.registry import register

PROVIDER = "claude-code"
_ABSENT: Any = object()
_ROLES = {"user", "assistant", "system", "developer", "tool"}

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
_INTERRUPTIONS = {
    "[Request interrupted by user]",
    "[Request interrupted by user for tool use]",
}


class _HardError(Exception):
    """A parse failure the Rust reader reports as `failed/read_failed`."""


class _Rejected(Exception):
    """A line the Rust `Record` decode rejects (counted, not fatal)."""


class _Unprovable(Exception):
    """Ancestry the fold cannot prove; keeps the previous contribution."""


# ---------------------------------------------------------------------------
# The record model (json.rs), decoded strictly where the Rust types are


def _kind(value: Any) -> str:
    if value is _ABSENT:
        return "unknown"
    if not isinstance(value, str):
        raise _Rejected("record kind is not a string")
    return _KINDS.get(value, "unknown")


def _opt_str(record: dict[str, Any], key: str) -> str | None:
    value = record.get(key)
    if value is None:
        return None
    if not isinstance(value, str):
        raise _Rejected(f"field {key} is not a string")
    return value


def _lenient_str(record: dict[str, Any], key: str) -> str | None:
    value = record.get(key)
    return value if isinstance(value, str) else None


def _lenient_bool(record: dict[str, Any], key: str) -> bool | None:
    value = record.get(key)
    return value if type(value) is bool else None


def _req_bool(record: dict[str, Any], key: str) -> bool:
    value = record.get(key, False)
    if type(value) is not bool:
        raise _Rejected(f"field {key} is not a boolean")
    return value


def _stringify(value: Any) -> str:
    """json::stringify: a string value renders as itself, else compact JSON."""

    if isinstance(value, str):
        return value
    return compact_json(value)


class _Block:
    def __init__(self, record: dict[str, Any]) -> None:
        self.kind = _kind(record.get("type", _ABSENT))
        self.text = _opt_str(record, "text")
        self.thinking = _opt_str(record, "thinking")
        self.name = _opt_str(record, "name")
        self.id = _opt_str(record, "id")
        self.tool_use_id = _opt_str(record, "tool_use_id")
        self.title = _opt_str(record, "title")
        self.image_url = _opt_str(record, "image_url")
        is_error = record.get("is_error")
        if is_error is not None and type(is_error) is not bool:
            raise _Rejected("block is_error is not a boolean")
        self.is_error = is_error
        content = record.get("content")
        self.content = _decode_content(content) if content is not None else None
        source = record.get("source")
        if source is not None:
            self._media_source(source)
        # Opaque tool data: a present JSON null is distinct from absence.
        self.arguments = record.get("arguments", _ABSENT)
        self.input = record.get("input", _ABSENT)

    @staticmethod
    def _media_source(source: Any) -> None:
        if not isinstance(source, dict):
            raise _Rejected("media source is not an object")
        kind = source.get("type")
        if not isinstance(kind, str):
            raise _Rejected("media source type is not a string")
        if kind == "base64":
            if not isinstance(source.get("media_type"), str) or not isinstance(
                source.get("data"), str
            ):
                raise _Rejected("base64 media source is incomplete")
        elif kind == "url":
            if not isinstance(source.get("url"), str):
                raise _Rejected("url media source is incomplete")

    def flatten(self) -> str | None:
        if self.text is not None:
            return self.text
        if self.content is not None and self.content[0] == "text":
            return self.content[1]  # type: ignore[return-value]
        if self.kind in ("image", "input_image", "document"):
            default = "document" if self.kind == "document" else "image"
            return f"[Attachment: {self.title or default}]"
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
            return _flatten(self.content)
        return None

    def tools(self) -> tuple[list[ToolCallActivity], list[ToolResultActivity]]:
        if self.kind == "tool_use":
            return (
                [
                    ToolCallActivity(
                        name=self.name,
                        call_id=self.id,
                        input=None if self.input is _ABSENT else self.input,
                        input_present=self.input is not _ABSENT,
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
                        input_present=self.arguments is not _ABSENT,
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


# A decoded Content: ("text", str) | ("blocks", [_Block]) | ("block", _Block)
type _Content = tuple[str, Any]


def _decode_content(value: Any) -> _Content:
    if isinstance(value, str):
        return ("text", value)
    if isinstance(value, list):
        return (
            "blocks",
            [_Block(_block_record(item)) for item in value],
        )
    if isinstance(value, dict):
        return ("block", _Block(value))
    raise _Rejected("content matches no known shape")


def _block_record(value: Any) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise _Rejected("content block is not an object")
    return value


def _flatten(content: _Content) -> str | None:
    kind, value = content
    if kind == "text":
        return value
    if kind == "block":
        return value.flatten()
    parts = [part for block in value if (part := block.flatten()) is not None]
    if not parts:
        return None
    return "\n".join(parts)


def _projected(content: _Content) -> tuple[str, str | None] | None:
    flat = _flatten(content)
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
            and (part := block.flatten()) is not None
        )
        return flat, projection
    return flat, None


def _content_tools(
    content: _Content,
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


# ---------------------------------------------------------------------------
# Extracted messages (parsers.rs::claude_message)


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


_GIT_CACHE: dict[str, str | None] = {}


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


# ---------------------------------------------------------------------------
# Native ancestry (parsers/claude.rs, parsers/claude/replay.rs)
#
# An ancestry value is ("missing",) | ("root",) | ("parent", uuid) |
# ("ambiguous",); a record's parent link is one of the first three.

type _Ancestry = tuple[str, str | None]


def _known(link: tuple[str, str | None]) -> _Ancestry:
    return link  # type: ignore[return-value]


class _Identity:
    def __init__(self) -> None:
        self.parents: dict[str, _Ancestry] = {}
        self.keys: list[str | None] = []
        self.agent: str | None = None
        self.conflicting_agents = False
        self.unmarked_agent_record = False
        self.session: str | None = None
        self.sessions: set[str] = set()
        self.transitions: set[int] = set()
        # Replay state (replay.rs).
        self.anchor: str | None = None
        self.last_duplicate: str | None = None
        self.duplicates: dict[str, _Ancestry] = {}

    # -- replay.rs ----------------------------------------------------------

    def _replay_clear(self) -> None:
        self.anchor = None
        self.last_duplicate = None
        self.duplicates.clear()

    def interrupt(self) -> None:
        self._replay_clear()

    def _replay_observe(self, raw: _Record) -> None:
        boundary = (
            raw.kind == "system"
            and raw.subtype == "compact_boundary"
            and raw.parent[0] == "root"
        )
        parent = raw.parent
        uuid = raw.uuid
        if uuid is None:
            if raw.kind in ("user", "assistant"):
                self._replay_clear()
            return
        known = self.parents.get(uuid)
        if known is not None:
            if self.last_duplicate is None:
                self.duplicates.clear()
            saved = self.duplicates.get(uuid)
            if known[0] != "ambiguous" and known != parent:
                if (
                    saved is None
                    or saved[0] != "parent"
                    and saved[0] != "root"
                    and saved[0] != "missing"
                ):
                    # saved is not a Known ancestry
                    if saved is None or saved == ("ambiguous", None):
                        self.duplicates[uuid] = known
                self.parents[uuid] = ("ambiguous", None)
            elif saved is None:
                self.duplicates[uuid] = ("ambiguous", None)
            self.last_duplicate = uuid
            return
        proven = False
        if boundary and self.anchor is not None:
            proven = (
                raw.logical_parent == self.anchor
                and self.anchor not in self.duplicates
                and raw.preserved_tail is not None
                and raw.preserved_tail == self.anchor
            )
        if proven:
            for key, original in self.duplicates.items():
                if original != ("ambiguous", None):
                    self.parents[key] = original
        linked_hook = (
            raw.kind == "system"
            and raw.subtype == "stop_hook_summary"
            and self.last_duplicate is not None
            and parent == ("parent", self.last_duplicate)
        )
        if linked_hook:
            self.last_duplicate = None
        else:
            self._replay_clear()
        self.anchor = uuid
        self.parents[uuid] = _known(parent)

    # -- claude.rs Identity ---------------------------------------------------

    def observe(self, raw: _Record) -> None:
        agent = raw.agent_id
        if agent:
            if self.agent is not None and self.agent != agent:
                self.conflicting_agents = True
            if self.agent is None:
                self.agent = agent
            dialogue_record = raw.kind in ("user", "assistant")
            self.unmarked_agent_record |= (
                dialogue_record and raw.is_sidechain is not True
            )
        self._replay_observe(raw)

    def capture_session(self, next_session: str | None) -> None:
        if next_session is None or self.session == next_session:
            return
        if next_session in self.sessions:
            raise _Unprovable("Claude transcript interleaves session identities")
        self.sessions.add(next_session)
        if self.session is not None:
            self.transitions.add(len(self.keys))
        self.session = next_session

    def thread_id(self, fallback: str) -> str:
        session = self.session if self.session is not None else fallback
        if self.agent is None:
            return session
        return stable_id("claude-agent", [session, self.agent])

    def normalize(
        self, thread: str, messages: list[_FoldMessage]
    ) -> list[tuple[_FoldMessage, str | None]]:
        """parsers/claude.rs::normalize + claude.rs::reconcile (all current)."""

        if self.conflicting_agents:
            raise _Unprovable("Claude transcript contains multiple agent identities")
        if len(messages) != len(self.keys):
            raise _Unprovable("Claude message identities are incomplete")
        first: dict[str, int] = {}
        for position, key in enumerate(self.keys):
            if key is not None and key not in first:
                first[key] = position
        contributions: list[tuple[_FoldMessage, str | None]] = []
        previous: tuple[str, int | None] | None = None  # (id, position)
        for ordinal, message in enumerate(messages):
            key = self.keys[ordinal]
            transition = ordinal in self.transitions
            ancestry = self.parents.get(key) if key is not None else None
            explicit_parent = (
                key is not None and ancestry is not None and ancestry[0] == "parent"
            )
            parent: tuple[str, int | None] | None
            if key is not None:
                message.native_id = stable_id("claude-message", [thread, key])
                if ancestry is None or ancestry[0] == "missing":
                    parent = previous
                elif ancestry[0] == "root":
                    parent = None
                elif ancestry[0] == "parent":
                    parent_uuid = ancestry[1]
                    assert parent_uuid is not None
                    parent = self._resolve_parent(thread, parent_uuid, first)
                else:
                    raise _Unprovable(
                        f"Claude native message {key} has conflicting ancestry"
                    )
            else:
                parent = previous
            if transition and (
                not explicit_parent
                or parent is None
                or parent[1] is None
                or parent[1] >= ordinal
            ):
                raise _Unprovable(
                    "Claude session transition is not linked to inherited dialogue"
                )
            previous = (message.native_id, ordinal)
            contributions.append((message, parent[0] if parent is not None else None))
        return _reconcile(contributions)

    def _resolve_parent(
        self, thread: str, parent: str, first: dict[str, int]
    ) -> tuple[str, int | None] | None:
        current = parent
        visited: set[str] = set()
        while True:
            if current in first:
                return stable_id("claude-message", [thread, current]), first[current]
            ancestry = self.parents.get(current)
            if ancestry is None:
                return stable_id("claude-message", [thread, current]), None
            if ancestry[0] == "parent":
                next_uuid = ancestry[1]
                assert next_uuid is not None
                if next_uuid in visited:
                    raise _Unprovable("Claude message ancestry contains a cycle")
                visited.add(next_uuid)
                current = next_uuid
                continue
            if ancestry[0] in ("root", "missing"):
                return None
            raise _Unprovable(
                f"Claude native message {current} has conflicting ancestry"
            )


def _narrower(candidate: str | None, kept: str | None, content: str) -> bool:
    def size(projection: str | None) -> int:
        return len(projection) if projection is not None else len(content)

    # Rust compares (size, Option<&str>) with None < Some(_).
    candidate_rank = (size(candidate), 0 if candidate is None else 1, candidate or "")
    kept_rank = (size(kept), 0 if kept is None else 1, kept or "")
    return candidate_rank < kept_rank


def _reconcile(
    contributions: list[tuple[_FoldMessage, str | None]],
) -> list[tuple[_FoldMessage, str | None]]:
    """claude.rs::reconcile_readings for copies all read the current way."""

    nodes: dict[str, dict[str, Any]] = {}
    order: list[str] = []
    for message, parent in contributions:
        message_id = message.native_id
        node = nodes.get(message_id)
        if node is None:
            nodes[message_id] = {
                "message": message,
                "parent": parent,
                "created_at": message.created_at,
            }
            order.append(message_id)
            continue
        previous: _FoldMessage = node["message"]
        differing = None
        if previous.role != message.role:
            differing = "role"
        elif previous.content != message.content:
            differing = "content"
        elif previous.created_at != message.created_at:
            differing = "time"
        elif node["parent"] != parent:
            differing = "parent"
        if differing is not None:
            raise _Unprovable(
                "Claude native message identity has conflicting content or "
                f"ancestry (message {message_id}: {differing} differs "
                "between session files)"
            )
        if _narrower(message.dialogue_text, previous.dialogue_text, message.content):
            previous.dialogue_text = message.dialogue_text
        if not previous.calls and message.calls:
            previous.calls = message.calls
        if not previous.results and message.results:
            previous.results = message.results
        for field in ("model_observed",):
            incoming = getattr(message, field)
            kept = getattr(previous, field)
            if kept is not None and incoming is not None and kept != incoming:
                raise _Unprovable(
                    "Claude native message identity has conflicting model "
                    f"(message {message_id} differs between session files)"
                )
            if kept is None:
                setattr(previous, field, incoming)
    children: dict[str, list[str]] = {}
    ready: list[tuple[tuple[int, int, str], str]] = []

    def ready_key(node: dict[str, Any], message_id: str) -> tuple[int, int, str]:
        created = node["created_at"]
        if created is None:
            return (0, 0, message_id)
        return (1, created, message_id)

    for message_id in order:
        node = nodes[message_id]
        parent = node["parent"]
        if parent is not None and parent in nodes:
            children.setdefault(parent, []).append(message_id)
        else:
            ready.append((ready_key(node, message_id), message_id))
    ready.sort()
    emitted: list[tuple[_FoldMessage, str | None]] = []
    positions: set[str] = set()
    remaining = set(order)
    heap = [(key, message_id) for key, message_id in ready]
    heapq.heapify(heap)
    while heap:
        _, message_id = heapq.heappop(heap)
        node = nodes[message_id]
        parent = node["parent"]
        context_parent = parent if parent in positions else None
        emitted.append((node["message"], context_parent))
        positions.add(message_id)
        remaining.discard(message_id)
        for child in children.get(message_id, []):
            heapq.heappush(heap, (ready_key(nodes[child], child), child))
    if remaining:
        raise _Unprovable("Claude message ancestry contains a cycle")
    return emitted


# ---------------------------------------------------------------------------
# The fold (parsers/fold.rs)


class _FoldMessage:
    def __init__(self, extracted: _Extracted, fold_id: str) -> None:
        self.native_id = fold_id
        self.role = extracted.role
        self.content = extracted.content
        self.dialogue_text = extracted.dialogue_text
        self.created_at = extracted.created_at
        self.calls = extracted.calls
        self.results = extracted.results
        self.model_observed = extracted.model_observed


class _Fold:
    def __init__(self, path: Path) -> None:
        self.path = path
        self.rejected_count = 0
        self.first_issue: dict[str, Any] | None = None
        self.readable_after = False
        self.messages: list[_FoldMessage] = []
        self.project: str | None = None
        self.repository: str | None = None
        self.named: str | None = None
        self.identity = _Identity()
        self.ended: _Unprovable | None = None

    def _diagnostics(self) -> ReadDiagnostics:
        return ReadDiagnostics(
            malformed_records=self.rejected_count,
            first_record_issue=self.first_issue,
        )

    def _capture_metadata(self, raw: _Record) -> None:
        source = raw.payload if raw.kind == "session_meta" and raw.payload else raw
        if self.project is None and source.cwd:
            self.project = _folder(source.cwd)
        if self.repository is None and source.repository_url:
            self.repository = source.repository_url

    def line(self, number: int, text: str, raw_line: bytes) -> None:
        if self.ended is not None or not text.strip():
            return
        try:
            raw = _decode_record(text)
        except _Rejected:
            self.rejected_count += 1
            if self.first_issue is None:
                issue = serde_json_error(raw_line)
                if issue is not None:
                    column, category = issue
                else:
                    column, category = len(raw_line), "data"
                self.first_issue = {
                    "provider": PROVIDER,
                    "source": str(self.path),
                    "line": number,
                    "column": column,
                    "category": category,
                }
            self.identity.interrupt()
            self.readable_after = False
            return
        self.readable_after = self.rejected_count != 0
        self._capture_metadata(raw)
        if raw.custom_title is not None:
            title = dialogue.title(raw.custom_title)
            if title is not None:
                self.named = title
        try:
            self.identity.observe(raw)
            extracted = _claude_message(raw)
            if extracted is None:
                return
            if not extracted.content.strip():
                return
            _clean_projection(extracted)
            self.identity.capture_session(extracted.session_id)
        except _Unprovable as error:
            self.ended = error
            return
        ordinal = len(self.messages)
        self.identity.keys.append(extracted.source_id)
        message_key = (
            extracted.source_id if extracted.source_id is not None else str(ordinal)
        )
        fold_id = stable_id("message", [PROVIDER, str(self.path), message_key])
        self.messages.append(_FoldMessage(extracted, fold_id))

    def read(self, data: bytes) -> None:
        position = 0
        number = 0
        while position < len(data):
            number += 1
            newline = data.find(b"\n", position)
            if newline == -1:
                chunk = data[position:]
                position = len(data)
            else:
                chunk = data[position:newline]
                position = newline + 1
            if chunk.endswith(b"\r"):
                chunk = chunk[:-1]
            if len(chunk) > MAX_RECORD_BYTES:
                raise _HardError("provider record exceeds the 8 MiB ingestion limit")
            try:
                text = chunk.decode("utf-8")
            except UnicodeDecodeError:
                raise _HardError("provider history contains invalid UTF-8") from None
            self.line(number, text, chunk)

    def finish(self) -> tuple[Chat | None, ReadDiagnostics]:
        if self.ended is not None:
            if self.rejected_count == 0:
                raise _HardError(str(self.ended))
            return None, self._diagnostics()
        if (self.rejected_count != 0 and not self.readable_after) or not self.messages:
            return None, self._diagnostics()
        fallback = stable_id("session", [PROVIDER, str(self.path)])
        thread = self.identity.thread_id(fallback)
        try:
            emitted = self.identity.normalize(thread, self.messages)
        except _Unprovable as error:
            if self.rejected_count == 0:
                raise _HardError(str(error)) from None
            return None, self._diagnostics()
        messages: list[Message | ToolCall | ToolResult] = []
        created_at: int | None = None
        updated_at: int | None = None
        title: str | None = None
        for message, context_parent in emitted:
            if message.created_at is not None:
                created_at = (
                    message.created_at
                    if created_at is None
                    else min(created_at, message.created_at)
                )
                updated_at = (
                    message.created_at
                    if updated_at is None
                    else max(updated_at, message.created_at)
                )
            if title is None and message.role == "user":
                projection = (
                    message.dialogue_text
                    if message.dialogue_text is not None
                    else message.content
                )
                title = dialogue.title(projection)
            messages.append(
                Message(
                    id=message.native_id,
                    role=cast("Role", message.role),
                    text=message.content,
                    dialogue_text=message.dialogue_text,
                    at=message.created_at,
                    parent=context_parent if context_parent is not None else "",
                    model=message.model_observed,
                    tool_calls=message.calls,
                    tool_results=message.results,
                )
            )
        repository = self.repository
        if repository is None and self.project is not None:
            repository = _repository_origin(self.project)
        chat = Chat(
            id=thread,
            title=self.named if self.named is not None else title,
            project=self.project,
            repository=repository,
            started_at=created_at,
            updated_at=updated_at,
            messages=messages,
        )
        return chat, self._diagnostics()


# ---------------------------------------------------------------------------
# Discovery and read


def _accept(path: Path, explicit: bool) -> bool:
    return path.suffix.lower() == ".jsonl"


def _meta_candidate(path: Path) -> Path | None:
    name = path.name
    if name.startswith("agent-") and name.endswith(".jsonl"):
        agent = name[len("agent-") : -len(".jsonl")]
        if agent:
            return path.with_name(f"agent-{agent}.meta.json")
    return None


def _enumerate(roots: tuple[Path, ...]) -> Iterator[Located | SourceProblem]:
    for item in walk_roots(roots, _accept):
        if isinstance(item, SourceProblem):
            yield item
            continue
        stamp = stamp_plain_file(item)
        candidate = _meta_candidate(item)
        if candidate is not None:
            stamp = fold_dependencies(
                stamp, (Dependency(path=candidate, optional=True),)
            )
        yield Located(
            source=stamp.source(connector_source_key(item)),
            path=item,
            stamp=stamp,
        )


def discover(roots: tuple[Path, ...]) -> tuple[list[Source], bool]:
    return discover_from(_enumerate, roots)


def _parse(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    try:
        data = located.path.read_bytes()
    except OSError as error:
        raise _HardError(str(error)) from None
    fold = _Fold(located.path)
    fold.read(data)
    return fold.finish()


def read(
    roots: tuple[Path, ...], source: Source
) -> tuple[Source, Chat | None, ReadDiagnostics]:
    return read_stable(_enumerate, _parse, roots, source)


def main() -> None:
    serve(discover, read, read_batch=True, read_current=True)


register(
    "claude",
    module="mash.connectors.claude",
    rust_provider="claude-code",
)


if __name__ == "__main__":
    main()

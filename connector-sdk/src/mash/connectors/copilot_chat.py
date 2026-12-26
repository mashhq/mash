"""Copilot Chat reader: VS Code `state.vscdb` catalogs + session transcripts.

A faithful port of the Rust reader in `crates/mash-ingest/src/copilot.rs`
(the `chat` submodule: `chat.rs`, `chat/discovery.rs`, `chat/models.rs`,
`chat/replay.rs`, `chat/metadata.rs`). A `state.vscdb` holds a catalog of
chat sessions; each session's transcript is a JSON snapshot
(`<id>.json`) or an append-only mutation log (`<id>.jsonl`) that replays
into a snapshot. A prompt and the first passage of its reply keep the
identities they have always had; thinking, tool calls, tool results and
uninterpreted parts become their own messages between them.

Hard parse failures raise :class:`_HardError`; through the SDK serve loop
they surface as an incomplete read with no diagnostics — the named SDK
limitation carried in the Stage 1 batch report (the Rust reader reports
them as `failed`/`read_failed`). A mutation log with unreadable lines is
different: interpretation stops at the first bad line and the read reports
diagnostics with no chat, exactly as the Rust `guarded` wrapper does.
"""

from __future__ import annotations

import json
import sqlite3
from collections.abc import Iterator
from pathlib import Path
from typing import Any, TypeGuard
from urllib.parse import unquote_to_bytes, urlparse

from mash.connector import (
    Chat,
    Execution,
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
    read_stable,
    serde_json_error,
    sqlite_read_only,
    stamp_session_store,
    with_activity,
)
from mash.connectors.registry import register

PROVIDER = "copilot"
_CATALOG_KEY = "chat.ChatSessionStore.index"
_MAX_NODES = 65_536
_MAX_DEPTH = 128
_MAX_LABEL_BYTES = 4096


class _HardError(Exception):
    """A parse failure the Rust reader reports as `failed/read_failed`."""


def _invalid(message: str) -> _HardError:
    return _HardError(f"Copilot Chat: {message}")


# ---------------------------------------------------------------------------
# Strict JSON decoding, mirroring records::decode + the serde schemas
#
# serde rejects wrong types, missing required fields, out-of-range integers
# and non-finite numbers; records::decode additionally bounds the byte size,
# the node count and the nesting depth before the typed decode runs. The
# helpers below reproduce that contract for the fields the reader consumes.
# Unknown fields are ignored, as they are in the Rust schemas.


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
    """Node-count and depth budget of `records::json::validate`."""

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
                remaining -= 1  # keys are nodes too
                if remaining < 0:
                    raise _invalid(
                        "provider JSON exceeds the structural ingestion limit"
                    )
                stack.append((item, depth + 1))
        elif isinstance(node, list):
            stack.extend((item, depth + 1) for item in node)


def _is_int(value: object) -> TypeGuard[int]:
    return type(value) is int


def _req_str(record: dict[str, Any], key: str) -> str:
    value = record.get(key)
    if not isinstance(value, str):
        raise _invalid(f"invalid provider JSON schema: {key}")
    return value


def _opt_str(record: dict[str, Any], key: str) -> str | None:
    value = record.get(key)
    if value is None:
        return None
    if not isinstance(value, str):
        raise _invalid(f"invalid provider JSON schema: {key}")
    return value


def _req_i64(record: dict[str, Any], key: str) -> int:
    value = record.get(key)
    if not _is_int(value) or not -(2**63) <= value < 2**63:
        raise _invalid(f"invalid provider JSON schema: {key}")
    return value


def _opt_i64(record: dict[str, Any], key: str) -> int | None:
    value = record.get(key)
    if value is None:
        return None
    if not _is_int(value) or not -(2**63) <= value < 2**63:
        raise _invalid(f"invalid provider JSON schema: {key}")
    return value


def _opt_u32(record: dict[str, Any], key: str) -> int | None:
    value = record.get(key)
    if value is None:
        return None
    if not _is_int(value) or not 0 <= value < 2**32:
        raise _invalid(f"invalid provider JSON schema: {key}")
    return value


def _default_bool(record: dict[str, Any], key: str) -> bool:
    value = record.get(key)
    if value is None:
        return False
    if type(value) is not bool:
        raise _invalid(f"invalid provider JSON schema: {key}")
    return value


def _req_dict(value: object, what: str) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise _invalid(f"invalid provider JSON schema: {what}")
    return value


# ---------------------------------------------------------------------------
# Catalog (chat/discovery.rs)


class _Entry:
    def __init__(self, raw: dict[str, Any]) -> None:
        self.session_id = _req_str(raw, "sessionId")
        self.title = _req_str(raw, "title")
        self.last_message_date = _req_i64(raw, "lastMessageDate")
        self.working_directory = _opt_str(raw, "workingDirectory")
        self.is_external = _default_bool(raw, "isExternal")
        self.is_empty = _default_bool(raw, "isEmpty")


def _catalog(path: Path) -> dict[str, _Entry] | None:
    """The session catalog of one `state.vscdb`, or None when it has none."""

    try:
        connection = sqlite_read_only(path)
    except sqlite3.Error:
        raise _invalid("cannot open the VS Code state database") from None
    try:
        row = connection.execute(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master "
            "WHERE type='table' AND name='ItemTable')"
        ).fetchone()
        assert row is not None
        if not row[0]:
            return None
        row = connection.execute(
            "SELECT value AS data, length(CAST(value AS BLOB)) AS bytes "
            "FROM ItemTable WHERE key=?",
            (_CATALOG_KEY,),
        ).fetchone()
        if row is None:
            return None
        data, byte_count = row
        if not _is_int(byte_count) or not 0 <= byte_count <= MAX_RECORD_BYTES:
            raise _invalid("provider record exceeds the 8 MiB ingestion limit")
        if isinstance(data, bytes):
            raw = data
        elif isinstance(data, str):
            raw = data.encode("utf-8")
        else:
            raise _invalid("invalid provider JSON schema: catalog")
        catalog = _req_dict(_parse_json(raw), "catalog")
    except sqlite3.Error:
        raise _invalid("cannot read the VS Code state database") from None
    finally:
        connection.close()
    version = catalog.get("version")
    if not _is_int(version):
        raise _invalid("invalid provider JSON schema: catalog version")
    if version != 1:
        raise _invalid("unsupported session catalog version")
    raw_entries = catalog.get("entries")
    if not isinstance(raw_entries, dict):
        raise _invalid("invalid provider JSON schema: catalog entries")
    entries: dict[str, _Entry] = {}
    for session_id, raw_entry in raw_entries.items():
        entry = _Entry(_req_dict(raw_entry, "catalog entry"))
        if not entry.is_external and (
            session_id != entry.session_id
            or not _valid_id(session_id)
            or entry.last_message_date < 0
        ):
            raise _invalid("invalid catalog session identity or timestamp")
        entries[session_id] = entry
    return entries


def _valid_id(session_id: str) -> bool:
    return (
        bool(session_id.strip())
        and session_id not in (".", "..")
        and "/" not in session_id
        and "\\" not in session_id
        and "\0" not in session_id
    )


def _directory(db: Path) -> Path:
    parent = db.parent
    if parent.name == "globalStorage":
        return parent / "emptyWindowChatSessions"
    return parent / "chatSessions"


def _candidates(db: Path, session_id: str) -> list[Path]:
    if not _valid_id(session_id):
        raise _invalid("invalid session filename")
    directory = _directory(db)
    result = [
        directory / f"{session_id}.jsonl",
        directory / f"{session_id}.json",
    ]
    if db.parent.name == "globalStorage":
        user = db.parent.parent
        result.append(
            user
            / "workspaceStorage"
            / "no-workspace"
            / "chatSessions"
            / f"{session_id}.json"
        )
    return result


def _transcript(db: Path, session_id: str) -> Path:
    candidates = _candidates(db, session_id)
    for candidate in candidates:
        if candidate.exists():
            return candidate
    return candidates[1]


# ---------------------------------------------------------------------------
# Discovery: one database holds many chat-session sources


def _accept(path: Path, explicit: bool) -> bool:
    return path.name == "state.vscdb"


def _enumerate_store(path: Path) -> Iterator[Located]:
    entries = _catalog(path)
    if entries is None:
        return
    base = stamp_session_store(path)
    for session_id in sorted(entries):
        entry = entries[session_id]
        if entry.is_external or entry.is_empty:
            continue
        transcript = _transcript(path, session_id)
        dependencies = [Dependency(path=transcript)]
        for candidate in _candidates(path, session_id):
            if candidate == transcript:
                break
            dependencies.append(Dependency(path=candidate, optional=True))
        dependencies.append(
            Dependency(path=path.parent / "workspace.json", optional=True)
        )
        try:
            transcript.stat()
        except OSError:
            raise _invalid("cannot stat the chat transcript") from None
        activity = entry.last_message_date * 1_000_000
        if activity < 0 or activity >= 2**63:
            raise _invalid("timestamp out of range")
        stamp = with_activity(fold_dependencies(base, tuple(dependencies)), activity)
        yield Located(
            source=stamp.source(connector_source_key(path, f"chat:{session_id}")),
            path=path,
            session=session_id,
            stamp=stamp,
            extra={"transcript": transcript},
        )


def _enumerate(roots: tuple[Path, ...]) -> Iterator[Located | SourceProblem]:
    for item in walk_roots(roots, _accept):
        if isinstance(item, SourceProblem):
            yield item
            continue
        yield from _enumerate_store(item)


def discover(roots: tuple[Path, ...]) -> tuple[list[Source], bool]:
    return discover_from(_enumerate, roots)


def read(
    roots: tuple[Path, ...], source: Source
) -> tuple[Source, Chat | None, ReadDiagnostics]:
    return read_stable(_enumerate, _parse, roots, source)


def main() -> None:
    serve(discover, read, read_batch=True, read_current=True)


# ---------------------------------------------------------------------------
# Workspace locations (native::location + platform URI paths)


def _percent_decode(text: str) -> str | None:
    try:
        return unquote_to_bytes(text).decode("utf-8")
    except (UnicodeDecodeError, ValueError):
        return None


def _file_uri_path(uri: str) -> str | None:
    try:
        parsed = urlparse(uri)
    except ValueError:
        return None
    if parsed.scheme != "file":
        return None
    if parsed.netloc not in ("", "localhost"):
        return None
    return _percent_decode(parsed.path)


def _remote_uri_path(uri: str) -> str | None:
    try:
        parsed = urlparse(uri)
    except ValueError:
        return None
    if parsed.scheme != "vscode-remote" or not parsed.netloc:
        return None
    path = _percent_decode(parsed.path)
    if path is None or not path.startswith("/"):
        return None
    return path


def _location(uri: str) -> str | None:
    return _file_uri_path(uri) or _remote_uri_path(uri)


def _read_json_file(path: Path) -> Any:
    if not path.is_file():
        raise _invalid("snapshot must be a regular file")
    with path.open("rb") as stream:
        data = stream.read(MAX_RECORD_BYTES + 1)
    if len(data) > MAX_RECORD_BYTES:
        raise _invalid("snapshot exceeds the 8 MiB ingestion limit")
    return _parse_json(data)


def _project(db: Path) -> str | None:
    path = db.parent / "workspace.json"
    if not path.exists():
        return None
    workspace = _req_dict(_read_json_file(path), "workspace")
    folder = _opt_str(workspace, "folder")
    if folder is None:
        return None
    return _location(folder)


# ---------------------------------------------------------------------------
# Typed snapshot model (chat/models.rs + chat/metadata.rs)


def _as_uri(value: object) -> dict[str, Any] | None:
    if not isinstance(value, dict):
        return None
    scheme = value.get("scheme")
    path = value.get("path")
    external = value.get("external")
    if not isinstance(scheme, str) or not isinstance(path, str):
        return None
    if external is not None and not isinstance(external, str):
        return None
    return {"scheme": scheme, "path": path, "external": external}


# A Reference is ("symbol", name, uri) | ("location", None, uri)
# | ("uri", None, uri) | ("other", None, None), mirroring the untagged
# enum's trial order: Symbol, Location, Uri, Other.
def _as_reference(value: object) -> tuple[str, str | None, dict[str, Any] | None]:
    if isinstance(value, dict):
        name = value.get("name")
        location = value.get("location")
        if isinstance(name, str) and isinstance(location, dict):
            uri = _as_uri(location.get("uri"))
            if uri is not None:
                return ("symbol", name, uri)
        uri = _as_uri(value.get("uri"))
        if uri is not None:
            return ("location", None, uri)
        uri = _as_uri(value)
        if uri is not None:
            return ("uri", None, uri)
    return ("other", None, None)


def _uri_location(uri: dict[str, Any]) -> str:
    if uri["external"] is not None:
        return str(uri["external"])
    return f"{uri['scheme']}://{uri['path']}"


def _uri_label(uri: dict[str, Any]) -> str:
    if uri["scheme"] in ("http", "https"):
        return _uri_location(uri)
    path = str(uri["path"])
    for segment in reversed(path.split("/")):
        if segment:
            return segment
    return path


def _uri_line(uri: dict[str, Any], name: str | None) -> str:
    label = name if name is not None and name.strip() else _uri_label(uri)
    return f"File {label}: {_uri_location(uri)}"


def _reference_label(
    reference: tuple[str, str | None, dict[str, Any] | None],
) -> str | None:
    kind, name, uri = reference
    if kind == "symbol":
        return f"`{name}`"
    if uri is not None:
        return _uri_label(uri)
    return None


def _decode_prompt(value: object) -> str:
    if isinstance(value, str):
        return value
    if isinstance(value, dict):
        return _req_str(value, "text")
    raise _invalid("invalid provider JSON schema: message")


def _decode_display_text(value: object) -> str | None:
    if value is None:
        return None
    if isinstance(value, str):
        return value
    if isinstance(value, dict):
        return _req_str(value, "value")
    raise _invalid("invalid provider JSON schema: display text")


def _decode_text_value(value: object) -> str | None:
    """models::Text: a string, or chunks joined with newlines."""

    if value is None:
        return None
    if isinstance(value, str):
        return value
    if isinstance(value, list) and all(isinstance(item, str) for item in value):
        return "\n".join(value)
    raise _invalid("invalid provider JSON schema: text")


class _PartData:
    def __init__(self, raw: object) -> None:
        self.is_string = isinstance(raw, str)
        self.string_text: str = raw if isinstance(raw, str) else ""
        record = raw if isinstance(raw, dict) else None
        if record is None and not self.is_string:
            raise _invalid("invalid provider JSON schema: response part")
        self.kind: str | None = None
        self.text_chain = ""
        self.inline_reference: tuple[str, str | None, dict[str, Any] | None] | None = (
            None
        )
        self.tool_id: str | None = None
        self.tool_call_id: str | None = None
        self.invocation: str | None = None
        self.past_tense: str | None = None
        self.result_details: Any = None
        self.has_result_details = False
        self.tool_specific: Any = None
        self.has_tool_specific = False
        if record is None:
            return
        kind = record.get("kind")
        if kind is not None:
            if not isinstance(kind, str):
                raise _invalid("invalid provider JSON schema: part kind")
            self.kind = (
                kind
                if kind
                in (
                    "markdownContent",
                    "markdownVuln",
                    "thinking",
                    "toolInvocationSerialized",
                    "inlineReference",
                )
                else "other"
            )
        value_text = _decode_text_value(record.get("value"))
        content = record.get("content")
        content_text = (
            _req_str(_req_dict(content, "markdown content"), "value")
            if content is not None
            else None
        )
        plain_text = _opt_str(record, "text")
        self.text_chain = (
            value_text
            if value_text is not None
            else content_text
            if content_text is not None
            else plain_text
            if plain_text is not None
            else ""
        )
        if record.get("inlineReference") is not None:
            self.inline_reference = _as_reference(record["inlineReference"])
        self.tool_id = _opt_str(record, "toolId")
        self.tool_call_id = _opt_str(record, "toolCallId")
        self.invocation = _decode_display_text(record.get("invocationMessage"))
        self.past_tense = _decode_display_text(record.get("pastTenseMessage"))
        if record.get("resultDetails") is not None:
            self.has_result_details = True
            self.result_details = record["resultDetails"]
        if record.get("toolSpecificData") is not None:
            self.has_tool_specific = True
            self.tool_specific = record["toolSpecificData"]


def _decode_response(value: object) -> list[_PartData] | None:
    if value is None:
        return None
    if isinstance(value, str):
        return [_PartData(value)]
    if isinstance(value, list):
        return [_PartData(item) for item in value]
    raise _invalid("invalid provider JSON schema: response")


def _decode_agent(value: object) -> str | None:
    """The agent's extension id value, or None when no agent is recorded."""

    if value is None:
        return None
    record = _req_dict(value, "agent")
    extension = record.get("extensionId")
    if extension is None:
        return None
    return _req_str(_req_dict(extension, "extensionId"), "value")


def _agent_is_copilot(extension_id: str | None) -> bool:
    if extension_id is None:
        return True
    return extension_id.lower() in ("github.copilot-chat", "github.copilot")


def _decode_variable_data(value: object) -> list[dict[str, Any]] | None:
    if value is None:
        return None
    record = _req_dict(value, "variableData")
    variables = record.get("variables")
    if variables is None:
        return []
    if not isinstance(variables, list):
        raise _invalid("invalid provider JSON schema: variables")
    decoded: list[dict[str, Any]] = []
    for variable in variables:
        item = _req_dict(variable, "variable")
        name = _opt_str(item, "name")
        reference = (
            _as_reference(item["value"]) if item.get("value") is not None else None
        )
        decoded.append({"name": name, "reference": reference})
    return decoded


def _references(variables: list[dict[str, Any]] | None) -> list[str]:
    lines: list[str] = []
    for variable in variables or []:
        reference = variable["reference"]
        if reference is None:
            continue
        uri = reference[2]
        if uri is None:
            continue
        line = _uri_line(uri, variable["name"])
        if line not in lines:
            lines.append(line)
    return lines


class _Turn:
    def __init__(self, raw: object) -> None:
        record = _req_dict(raw, "request")
        self.request_id = _req_str(record, "requestId")
        self.message_text = _decode_prompt(record.get("message"))
        self.timestamp = _opt_i64(record, "timestamp")
        self.response_timestamp = _opt_i64(record, "responseTimestamp")
        self.response = _decode_response(record.get("response"))
        model_state = record.get("modelState")
        self.model_completed_at = (
            _opt_i64(_req_dict(model_state, "modelState"), "completedAt")
            if model_state is not None
            else None
        )
        self.model_id = _opt_str(record, "modelId")
        result = record.get("result")
        self.resolved_model: str | None = None
        if result is not None:
            metadata = _req_dict(result, "result").get("metadata")
            if metadata is not None:
                self.resolved_model = _opt_str(
                    _req_dict(metadata, "result metadata"), "resolvedModel"
                )
        self.agent_extension = _decode_agent(record.get("agent"))
        self.variables = _decode_variable_data(record.get("variableData"))
        self.is_hidden = _default_bool(record, "isHidden")
        self.hidden_from_transcript = _default_bool(record, "hiddenFromTranscript")
        self.prompt_hidden = _default_bool(record, "requestHiddenFromTranscript")
        self.is_system_initiated = _default_bool(record, "isSystemInitiated")

    def completed_at(self) -> int | None:
        if self.response_timestamp is not None:
            return self.response_timestamp
        return self.model_completed_at


class _Snapshot:
    def __init__(self, raw: object) -> None:
        record = _req_dict(raw, "snapshot")
        self.version = _opt_u32(record, "version")
        self.session_id = _req_str(record, "sessionId")
        self.creation_date = _req_i64(record, "creationDate")
        self.custom_title = _opt_str(record, "customTitle")
        self.computed_title = _opt_str(record, "computedTitle")
        self.working_directory = _opt_str(record, "workingDirectory")
        repo = record.get("repoData")
        self.remote_url = (
            _opt_str(_req_dict(repo, "repoData"), "remoteUrl")
            if repo is not None
            else None
        )
        requests = record.get("requests")
        if not isinstance(requests, list):
            raise _invalid("invalid provider JSON schema: requests")
        self.requests: list[_Turn] = [_Turn(item) for item in requests]


# ---------------------------------------------------------------------------
# Tool execution measurements (chat/metadata.rs)


_DECODE_FAIL: Any = object()


def _tool_data_int(record: dict[str, Any], key: str) -> Any:
    """An Option<i64> of the ToolData schema; _DECODE_FAIL marks a bad type."""

    value = record.get(key)
    if value is None:
        return None
    if not _is_int(value):
        return _DECODE_FAIL
    return value


def _execution(value: Any) -> Execution | None:
    """metadata::execution: only the terminal and subagent kinds measure."""

    if not isinstance(value, dict):
        return None
    kind = value.get("kind")
    if kind == "terminal":
        state = value.get("terminalCommandState")
        if not isinstance(state, dict):
            return None
        duration = _tool_data_int(state, "duration")
        exit_code = _tool_data_int(state, "exitCode")
        if duration is _DECODE_FAIL or exit_code is _DECODE_FAIL:
            return None
        status = None
        if exit_code is not None:
            status = "completed" if exit_code == 0 else "failed"
        duration_ms = duration if _is_int(duration) and duration >= 0 else None
        execution = Execution(
            status=status,
            duration_ms=duration_ms,
            duration_source="provider" if duration_ms is not None else None,
        )
        return execution if (status is not None or duration_ms is not None) else None
    if kind == "subagent":
        started = _tool_data_int(value, "startedAt")
        duration = _tool_data_int(value, "duration")
        active = value.get("isActive")
        if started is _DECODE_FAIL or duration is _DECODE_FAIL:
            return None
        if active is not None and type(active) is not bool:
            return None
        status = None
        if active is not None:
            status = "running" if active else "completed"
        duration_ms = duration if _is_int(duration) and duration >= 0 else None
        started_at = started if _is_int(started) and started >= 0 else None
        if status is None and duration_ms is None and started_at is None:
            return None
        return Execution(
            status=status,
            duration_ms=duration_ms,
            started_at=started_at,
            duration_source="provider" if duration_ms is not None else None,
        )
    return None


# ---------------------------------------------------------------------------
# Normalisation (chat.rs normalize + the Reply passage machinery)


def _valid_model_label(value: str | None) -> str | None:
    if value is None or value == "<synthetic>":
        return None
    if not value.strip() or len(value.encode("utf-8")) > _MAX_LABEL_BYTES:
        return None
    if any(ord(character) < 0x20 or ord(character) == 0x7F for character in value):
        return None
    return value


class _Row:
    def __init__(
        self,
        *,
        origin: str,
        suffix: str | None,
        role: Role,
        content: str,
        projection: str,
        created_at: int | None,
    ) -> None:
        self.origin = origin
        self.suffix = suffix
        self.role = role
        self.content = content
        self.projection = projection
        self.created_at = created_at
        self.tool_calls: list[ToolCallActivity] = []
        self.tool_results: list[ToolResultActivity] = []
        self.model: str | None = None
        self.model_requested: str | None = None


class _Reply:
    """One response in recorded order: passages with rows between them."""

    def __init__(self, *, visible: bool, created_at: int | None) -> None:
        self.rows: list[_Row] = []
        self.visible = visible
        self.created_at = created_at
        self._passage_start: int | None = None
        self._passage_text = ""
        self._passage_references: list[str] = []
        self._named = False

    def _context(
        self,
        suffix: str,
        role: Role,
        content: str,
    ) -> _Row:
        self.flush()
        row = _Row(
            origin="assistant",
            suffix=suffix,
            role=role,
            content=content,
            projection="",
            created_at=self.created_at,
        )
        self.rows.append(row)
        return row

    def _open_passage(self, start: int) -> None:
        if self._passage_start is None:
            self._passage_start = start
            self._passage_text = ""
            self._passage_references = []

    def flush(self) -> None:
        if self._passage_start is None:
            return
        start = self._passage_start
        text = self._passage_text
        references = self._passage_references
        self._passage_start = None
        self._passage_text = ""
        self._passage_references = []
        if not text.strip():
            return
        projection = dialogue.visible("assistant", text) if self.visible else ""
        content = text
        for line in references:
            content += f"\n{line}"
        suffix = f"text:{start}" if self._named else None
        self._named = True
        self.rows.append(
            _Row(
                origin="assistant",
                suffix=suffix,
                role="assistant",
                content=content,
                projection=projection,
                created_at=self.created_at,
            )
        )

    def part(self, index: int, part: _PartData) -> None:
        if part.is_string:
            self._open_passage(index)
            self._passage_text += part.string_text
            return
        kind = part.kind
        if kind is None or kind in ("markdownContent", "markdownVuln"):
            self._open_passage(index)
            self._passage_text += part.text_chain
            return
        if kind == "thinking":
            if part.text_chain.strip():
                self._context(
                    f"thinking:{index}",
                    "assistant",
                    f"[Thinking] {part.text_chain}",
                )
            return
        if kind == "inlineReference":
            reference = part.inline_reference
            label = _reference_label(reference) if reference is not None else None
            if label is None:
                return
            self._open_passage(index)
            self._passage_text += label
            uri = reference[2] if reference is not None else None
            if uri is not None and _uri_label(uri) != _uri_location(uri):
                line = _uri_line(uri, None)
                if line not in self._passage_references:
                    self._passage_references.append(line)
            return
        if kind == "toolInvocationSerialized":
            execution = (
                _execution(part.tool_specific) if part.has_tool_specific else None
            )
            narration_lines = [part.text_chain, part.invocation, part.past_tense]
            if part.has_tool_specific:
                narration_lines.append(compact_json(part.tool_specific))
            narration = "\n".join(line for line in narration_lines if line)
            name = part.tool_id
            content = f"Tool: {name}" if name is not None else "Tool"
            if narration:
                content += f"\n{narration}"
            key = part.tool_call_id if part.tool_call_id is not None else str(index)
            row = self._context(f"tool:{key}", "assistant", content)
            row.tool_calls.append(
                ToolCallActivity(
                    name=name,
                    call_id=part.tool_call_id,
                    input=None,
                    execution=execution,
                )
            )
            if part.has_result_details:
                details = part.result_details
                is_error = (
                    details.get("isError")
                    if isinstance(details, dict)
                    and type(details.get("isError")) is bool
                    else None
                )
                result_row = self._context(
                    f"result:{key}", "tool", compact_json(details)
                )
                result_row.tool_results.append(
                    ToolResultActivity(
                        call_id=part.tool_call_id,
                        is_error=is_error,
                        execution=execution,
                    )
                )
            return
        # kind == "other": uninterpreted parts sit beside the reply.
        if part.text_chain:
            self._context(f"context:{index}", "assistant", part.text_chain)


def _normalize(
    session_id: str, requests: list[_Turn]
) -> tuple[list[Message | ToolCall | ToolResult], str | None, int | None]:
    messages: list[Message | ToolCall | ToolResult] = []
    identities: set[str] = set()
    summary_title: str | None = None
    summary_updated: int | None = None
    for request in requests:
        completed = request.completed_at()
        if (
            not request.request_id.strip()
            or request.request_id in identities
            or (request.timestamp is not None and request.timestamp < 0)
            or (completed is not None and completed < 0)
        ):
            raise _invalid("invalid request identity or timestamp")
        identities.add(request.request_id)
        visible = (
            not request.hidden_from_transcript
            and not request.is_hidden
            and _agent_is_copilot(request.agent_extension)
        )
        typed = not request.prompt_hidden and not request.is_system_initiated
        observed = _valid_model_label(request.resolved_model)
        requested = _valid_model_label(request.model_id)
        user_text = request.message_text
        projection = dialogue.visible("user", user_text) if visible and typed else ""
        content = user_text
        if content.strip():
            for line in _references(request.variables):
                content += f"\n{line}"
        reply = _Reply(
            visible=visible,
            created_at=completed if completed is not None else request.timestamp,
        )
        reply.rows.append(
            _Row(
                origin="user",
                suffix=None,
                role="user" if typed else "system",
                content=content,
                projection=projection,
                created_at=request.timestamp,
            )
        )
        for index, part in enumerate(request.response or []):
            reply.part(index, part)
        reply.flush()
        for row in reply.rows:
            if row.role == "assistant":
                row.model = observed
                row.model_requested = requested
            elif row.role == "user":
                row.model_requested = requested
            if not row.content.strip():
                continue
            identity = ["copilot-chat", session_id, request.request_id, row.origin]
            if row.suffix is not None:
                identity.append(row.suffix)
            message = Message(
                id=stable_id("message", identity),
                role=row.role,  # type: ignore[arg-type]
                text=row.content,
                dialogue_text=row.projection,
                at=row.created_at,
                model=row.model,
                model_requested=row.model_requested,
                tool_calls=row.tool_calls,
                tool_results=row.tool_results,
            )
            messages.append(message)
            if row.created_at is not None:
                summary_updated = (
                    row.created_at
                    if summary_updated is None
                    else max(summary_updated, row.created_at)
                )
            if summary_title is None and row.role == "user":
                summary_title = dialogue.title(row.projection)
    return messages, summary_title, summary_updated


# ---------------------------------------------------------------------------
# Mutation-log replay (chat/replay.rs)


def _value_str(value: object, what: str) -> str:
    if not isinstance(value, str):
        raise _invalid(f"invalid provider JSON schema: {what}")
    return value


def _value_opt_str(value: object, what: str) -> str | None:
    if value is None:
        return None
    return _value_str(value, what)


def _value_opt_i64(value: object, what: str) -> int | None:
    if value is None:
        return None
    if not _is_int(value) or not -(2**63) <= value < 2**63:
        raise _invalid(f"invalid provider JSON schema: {what}")
    return value


def _value_opt_u32(value: object, what: str) -> int | None:
    if value is None:
        return None
    if not _is_int(value) or not 0 <= value < 2**32:
        raise _invalid(f"invalid provider JSON schema: {what}")
    return value


def _value_opt_bool(value: object, what: str) -> bool:
    if type(value) is not bool:
        raise _invalid(f"invalid provider JSON schema: {what}")
    return value


class _Operation:
    def __init__(self, raw: object) -> None:
        record = _req_dict(raw, "mutation")
        kind = record.get("kind")
        if not _is_int(kind) or kind not in (0, 1, 2, 3):
            raise _invalid("unsupported mutation kind")
        self.kind = kind
        self.path: list[tuple[str, Any]] | None = None
        raw_path = record.get("k")
        if raw_path is not None:
            if not isinstance(raw_path, list):
                raise _invalid("invalid mutation path")
            path: list[tuple[str, Any]] = []
            for segment in raw_path:
                if isinstance(segment, str):
                    path.append(("field", segment))
                elif _is_int(segment) and 0 <= segment < 2**64:
                    path.append(("index", segment))
                else:
                    raise _invalid("invalid mutation path")
            self.path = path
        self.value: Any = record.get("v")
        index = record.get("i")
        if index is not None and not (_is_int(index) and 0 <= index < 2**64):
            raise _invalid("invalid mutation index")
        self.index: int | None = index


def _required(value: Any, what: str) -> Any:
    if value is None:
        raise _invalid(f"missing mutation value: {what}")
    return value


_SESSION_FIELDS = (
    "sessionId",
    "version",
    "creationDate",
    "customTitle",
    "computedTitle",
    "workingDirectory",
    "repoData",
)


def _set_request(
    request: _Turn, path: list[tuple[str, Any]], value: Any, delete: bool
) -> None:
    if not path or path[0][0] != "field":
        raise _invalid("invalid request mutation path")
    field = path[0][1]
    if len(path) == 2 and field == "message" and path[1] == ("field", "text"):
        request.message_text = _value_str(_required(value, "message text"), "message")
        return
    if len(path) != 1:
        if field in (
            "message",
            "requestId",
            "response",
            "timestamp",
            "responseTimestamp",
            "modelId",
            "result",
            "hiddenFromTranscript",
            "requestHiddenFromTranscript",
            "isHidden",
            "isSystemInitiated",
        ):
            raise _invalid("unsupported mutation into a transcript field")
        return
    if field == "requestId":
        request.request_id = _value_str(_required(value, "requestId"), "requestId")
    elif field == "message":
        request.message_text = _decode_prompt(_required(value, "message"))
    elif field == "response":
        request.response = _decode_response(value)
    elif field == "agent":
        request.agent_extension = _decode_agent(value)
    elif field == "variableData":
        request.variables = _decode_variable_data(value)
    elif field == "timestamp":
        request.timestamp = _value_opt_i64(value, "timestamp")
    elif field == "responseTimestamp":
        request.response_timestamp = _value_opt_i64(value, "responseTimestamp")
    elif field == "modelState":
        request.model_completed_at = (
            _opt_i64(_req_dict(value, "modelState"), "completedAt")
            if value is not None
            else None
        )
    elif field == "modelId":
        request.model_id = _value_opt_str(value, "modelId")
    elif field == "result":
        resolved = None
        if value is not None:
            metadata = _req_dict(value, "result").get("metadata")
            if metadata is not None:
                resolved = _opt_str(
                    _req_dict(metadata, "result metadata"), "resolvedModel"
                )
        request.resolved_model = resolved
    elif field in (
        "isHidden",
        "hiddenFromTranscript",
        "requestHiddenFromTranscript",
        "isSystemInitiated",
    ):
        flag = False if delete else _value_opt_bool(_required(value, field), field)
        if field == "isHidden":
            request.is_hidden = flag
        elif field == "hiddenFromTranscript":
            request.hidden_from_transcript = flag
        elif field == "requestHiddenFromTranscript":
            request.prompt_hidden = flag
        else:
            request.is_system_initiated = flag


def _apply_requests(
    state: _Snapshot, path: list[tuple[str, Any]], operation: _Operation
) -> None:
    value = operation.value
    delete = operation.kind == 3
    if len(path) == 1:
        if operation.kind == 2:  # Push
            raw = value
            if raw is not None and not isinstance(raw, list):
                raise _invalid("invalid mutation array")
            items = [_Turn(item) for item in raw] if raw is not None else []
            if operation.index is not None:
                if operation.index > len(state.requests):
                    raise _invalid("mutation array index out of range")
                del state.requests[operation.index :]
            state.requests.extend(items)
            return
        if operation.kind == 1:  # Set
            raw = _required(value, "requests")
            if not isinstance(raw, list):
                raise _invalid("invalid provider JSON schema: requests")
            state.requests = [_Turn(item) for item in raw]
            return
        raise _invalid("cannot delete requests")
    if path[1][0] != "index":
        raise _invalid("invalid request index")
    index = path[1][1]
    if index >= len(state.requests):
        raise _invalid("request index out of range")
    request = state.requests[index]
    if len(path) == 2:
        if operation.kind != 1:
            raise _invalid("invalid request replacement")
        state.requests[index] = _Turn(_required(value, "request"))
        return
    if path[2] == ("field", "response"):
        if len(path) == 3 and operation.kind == 2:
            raw = value
            if raw is not None and not isinstance(raw, list):
                raise _invalid("invalid mutation array")
            items = [_PartData(item) for item in raw] if raw is not None else []
            if request.response is None:
                request.response = []
            if operation.index is not None:
                if operation.index > len(request.response):
                    raise _invalid("mutation array index out of range")
                del request.response[operation.index :]
            request.response.extend(items)
            return
        if len(path) == 4 and operation.kind == 1:
            if path[3][0] != "index":
                raise _invalid("invalid response index")
            part_index = path[3][1]
            if request.response is None or part_index >= len(request.response):
                raise _invalid("response index out of range")
            request.response[part_index] = _PartData(_required(value, "response part"))
            return
    if (
        operation.kind == 2
        and len(path) == 4
        and path[2]
        == (
            "field",
            "variableData",
        )
        and path[3] == ("field", "variables")
    ):
        raw = value
        if raw is not None and not isinstance(raw, list):
            raise _invalid("invalid mutation array")
        items = _decode_variable_data({"variables": raw}) if raw is not None else []
        if request.variables is None:
            request.variables = []
        if operation.index is not None:
            if operation.index > len(request.variables):
                raise _invalid("mutation array index out of range")
            del request.variables[operation.index :]
        request.variables.extend(items or [])
        return
    if operation.kind == 2:
        if path[2] in (("field", "message"), ("field", "response")):
            raise _invalid("invalid transcript array mutation")
        return
    _set_request(request, path[2:], value, delete)


def _apply(state: _Snapshot, operation: _Operation) -> None:
    path = operation.path
    if path is None:
        raise _invalid("missing mutation path")
    value = operation.value
    delete = operation.kind == 3
    if delete and value is not None:
        raise _invalid("delete mutation has a value")
    if not path or path[0][0] != "field":
        if not path and operation.kind in (1, 3):
            return
        raise _invalid("invalid mutation path")
    field = path[0][1]
    if field == "requests":
        _apply_requests(state, path, operation)
        return
    if operation.kind == 2:
        if field in _SESSION_FIELDS:
            raise _invalid("invalid session array mutation")
        return
    if len(path) != 1:
        if field in _SESSION_FIELDS:
            raise _invalid("unsupported mutation into a session field")
        return
    if field == "sessionId":
        state.session_id = _value_str(_required(value, "sessionId"), "sessionId")
    elif field == "version":
        state.version = _value_opt_u32(value, "version")
    elif field == "creationDate":
        created = _value_opt_i64(_required(value, "creationDate"), "creationDate")
        if created is None:
            raise _invalid("invalid provider JSON schema: creationDate")
        state.creation_date = created
    elif field == "customTitle":
        state.custom_title = _value_opt_str(value, "customTitle")
    elif field == "computedTitle":
        state.computed_title = _value_opt_str(value, "computedTitle")
    elif field == "workingDirectory":
        state.working_directory = _value_opt_str(value, "workingDirectory")
    elif field == "repoData":
        state.remote_url = (
            _opt_str(_req_dict(value, "repoData"), "remoteUrl")
            if value is not None
            else None
        )


def _read_log(path: Path, diagnostics: ReadDiagnostics) -> _Snapshot | None:
    """Replay a mutation log; None means unreadable lines were reported."""

    if not path.is_file():
        raise _invalid("log must be a regular file")
    state: _Snapshot | None = None
    stopped = False
    with path.open("rb") as stream:
        for number, raw in enumerate(stream, start=1):
            line = raw
            if line.endswith(b"\n"):
                line = line[:-1]
                if line.endswith(b"\r"):
                    line = line[:-1]
            if len(line) > MAX_RECORD_BYTES:
                if diagnostics.malformed_records:
                    return None
                raise _invalid("provider record exceeds the 8 MiB ingestion limit")
            try:
                text = line.decode("utf-8")
            except UnicodeDecodeError:
                if diagnostics.malformed_records:
                    return None
                raise _invalid("provider history contains invalid UTF-8") from None
            if not text.strip():
                continue
            failure = serde_json_error(line)
            if failure is not None:
                column, category = failure
                diagnostics.record(
                    provider=PROVIDER,
                    source=str(path),
                    line=number,
                    column=column,
                    category=category,
                )
                stopped = True
                continue
            if stopped:
                continue
            operation = _Operation(_parse_json(line))
            if operation.kind == 0:
                state = _Snapshot(_required(operation.value, "initial snapshot"))
            else:
                if state is None:
                    raise _invalid("log missing initial snapshot")
                _apply(state, operation)
    if diagnostics.malformed_records:
        return None
    if state is None:
        raise _invalid("empty operation log")
    return state


# ---------------------------------------------------------------------------
# Snapshot read (chat.rs snapshot)


def _parse(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    db = located.path
    session_id = located.session
    assert session_id is not None
    entries = _catalog(db)
    entry = entries.get(session_id) if entries is not None else None
    if entry is None or entry.is_external or entry.is_empty:
        raise _invalid("chat session is no longer in the catalog")
    transcript = _transcript(db, session_id)
    diagnostics = ReadDiagnostics()
    if transcript.suffix == ".jsonl":
        snapshot = _read_log(transcript, diagnostics)
        if snapshot is None:
            return None, diagnostics
    else:
        snapshot = _Snapshot(_read_json_file(transcript))
    if (
        snapshot.session_id != session_id
        or snapshot.version not in (None, 2, 3)
        or snapshot.creation_date < 0
    ):
        raise _invalid("unsupported snapshot version, session identity or timestamp")
    project = None
    working = (
        snapshot.working_directory
        if snapshot.working_directory is not None
        else entry.working_directory
    )
    if working is not None:
        project = _location(working)
    if project is None:
        project = _project(db)
    repository = snapshot.remote_url if snapshot.remote_url else None
    messages, summary_title, summary_updated = _normalize(session_id, snapshot.requests)
    title = (
        snapshot.custom_title
        if snapshot.custom_title is not None
        else snapshot.computed_title
    )
    if title is None or not title.strip():
        title = entry.title if entry.title.strip() else None
    if title is None:
        title = summary_title
    chat = Chat(
        id=stable_id("session", ["copilot-chat", session_id]),
        title=title,
        project=project,
        repository=repository,
        started_at=snapshot.creation_date,
        updated_at=max(entry.last_message_date, summary_updated or 0),
        messages=messages,
    )
    return chat, diagnostics


register(
    "copilot-chat",
    module="mash.connectors.copilot_chat",
    rust_provider="copilot",
)


if __name__ == "__main__":
    main()

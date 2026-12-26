"""Copilot chat decode layer split from copilot_chat for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

from pathlib import Path
from typing import Any
from urllib.parse import unquote_to_bytes, urlparse

from mash.connector import (
    Execution,
)
from mash.connectors.common import (
    MAX_RECORD_BYTES,
)

from .copilot_chat_fields import (
    _default_bool,
    _invalid,
    _is_int,
    _opt_i64,
    _opt_str,
    _opt_u32,
    _parse_json,
    _req_dict,
    _req_i64,
    _req_str,
)

_DECODE_FAIL: Any = object()

_MAX_LABEL_BYTES = 4096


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


def _valid_model_label(value: str | None) -> str | None:
    if value is None or value == "<synthetic>":
        return None
    if not value.strip() or len(value.encode("utf-8")) > _MAX_LABEL_BYTES:
        return None
    if any(ord(character) < 0x20 or ord(character) == 0x7F for character in value):
        return None
    return value

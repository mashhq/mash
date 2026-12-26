"""Copilot chat log layer split from copilot_chat for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

from pathlib import Path
from typing import Any

from mash.connector import (
    ReadDiagnostics,
)
from mash.connectors.common import (
    MAX_RECORD_BYTES,
    serde_json_error,
)

from .copilot_chat_decode import (
    _decode_agent,
    _decode_prompt,
    _decode_response,
    _decode_variable_data,
    _PartData,
    _Snapshot,
    _Turn,
)
from .copilot_chat_fields import (
    _invalid,
    _is_int,
    _opt_i64,
    _opt_str,
    _parse_json,
    _req_dict,
)

PROVIDER = "copilot"

_SESSION_FIELDS = (
    "sessionId",
    "version",
    "creationDate",
    "customTitle",
    "computedTitle",
    "workingDirectory",
    "repoData",
)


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

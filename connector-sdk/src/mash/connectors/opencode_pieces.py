"""Opencode pieces layer split from opencode for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

import base64
import json
from typing import Any

from mash.connector import (
    JSON,
    Attachment,
    Execution,
    Role,
    ToolCallActivity,
    ToolResultActivity,
)
from mash.connectors.common import (
    MAX_RECORD_BYTES,
    compact_json,
)

MAX_INPUT_BYTES = 64 * 1024 * 1024

MAX_RECORDS = 65_536

MAX_RETAINED_BYTES = 64 * 1024 * 1024

_STRING_BYTES = 24  # std::mem::size_of::<String>() on the reader's targets


class _HardError(Exception):
    """A parse failure the Rust reader reports as `failed/read_failed`."""


def _invalid(message: str) -> _HardError:
    return _HardError(message)


class _Budget:
    def __init__(self) -> None:
        self.input = 0
        self.records = 0
        self.retained = 0

    def read(self, byte_count: int) -> None:
        if byte_count < 0:
            raise _invalid("OpenCode session exceeds the ingestion memory limit")
        total = self.input + byte_count
        if total > MAX_INPUT_BYTES or self.records == MAX_RECORDS:
            raise _invalid("OpenCode session exceeds the ingestion memory limit")
        self.input = total
        self.records += 1

    def retain(self, byte_count: int) -> None:
        total = self.retained + byte_count
        if total > MAX_RETAINED_BYTES:
            raise _invalid("OpenCode session exceeds the ingestion memory limit")
        self.retained = total


def _bounded_json(data: object, byte_count: int) -> Any:
    if type(byte_count) is not int:
        raise _invalid("provider record byte count is not an integer")
    if byte_count > MAX_RECORD_BYTES:
        raise _invalid("provider record exceeds the 8 MiB ingestion limit")
    if isinstance(data, bytes):
        try:
            text = data.decode("utf-8")
        except UnicodeDecodeError as error:
            raise _invalid("provider record is not UTF-8") from error
    elif isinstance(data, str):
        text = data
    else:
        raise _invalid("provider record is not text")
    try:
        return json.loads(
            text,
            parse_constant=lambda value: (_ for _ in ()).throw(ValueError(value)),
        )
    except ValueError as error:
        raise _invalid("provider record is not valid JSON") from error


def _object(value: Any) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise _invalid("provider record is not a JSON object")
    return value


def _req_str(record: dict[str, Any], field: str) -> str:
    value = record.get(field)
    if not isinstance(value, str):
        raise _invalid(f"provider record field {field} is not a string")
    return value


def _opt_str(record: dict[str, Any], field: str) -> str | None:
    value = record.get(field)
    if value is None:
        return None
    if not isinstance(value, str):
        raise _invalid(f"provider record field {field} is not a string")
    return value


def _opt_int(record: dict[str, Any], field: str) -> int | None:
    value = record.get(field)
    if value is None:
        return None
    if type(value) is not int or not -(2**63) <= value < 2**63:
        raise _invalid(f"provider record field {field} is not an integer")
    return value


def _default_bool(record: dict[str, Any], field: str) -> bool:
    """A serde ``#[serde(default)]`` bool: absent is false, null is an error."""

    if field not in record:
        return False
    value = record[field]
    if type(value) is not bool:
        raise _invalid(f"provider record field {field} is not a boolean")
    return value


def _default_list(record: dict[str, Any], field: str) -> list[Any]:
    """A serde ``#[serde(default)]`` vector: absent is empty, null an error."""

    if field not in record:
        return []
    value = record[field]
    if not isinstance(value, list):
        raise _invalid(f"provider record field {field} is not a list")
    return value


def _loose_text(value: Any) -> str:
    """`Loose::text`: a string as itself, anything else as compact JSON."""

    if isinstance(value, str):
        return value
    return compact_json(value)


def _attachment(name: str, url: str) -> Attachment:
    if url.startswith("data:") and ";base64," in url:
        media_type, _, data = url[len("data:") :].partition(";base64,")
        try:
            return Attachment.embedded(
                name=name or "file",
                media_type=media_type or "application/octet-stream",
                data=_decode_base64(data),
            )
        except Exception:  # noqa: BLE001 - fall back to a metadata reference.
            pass
    return Attachment.external(
        name=name or "file", media_type="application/octet-stream"
    )


def _decode_base64(data: str) -> bytes:
    return base64.b64decode(data.encode(), validate=True)


class _Content:
    def __init__(self) -> None:
        self.attachments: list[Attachment] = []
        self.canonical: list[str] = []
        self.prose: list[str] = []
        self.retained = 0

    def append(self, canonical: str, prose: str | None) -> None:
        retained = (
            self.retained
            + len(canonical.encode())
            + _STRING_BYTES
            + (len(prose.encode()) + _STRING_BYTES if prose is not None else 0)
        )
        if retained > MAX_RETAINED_BYTES:
            raise _invalid("OpenCode session exceeds the ingestion memory limit")
        self.retained = retained
        self.canonical.append(canonical)
        if prose is not None:
            self.prose.append(prose)

    @classmethod
    def text(cls, text: str, searchable: bool) -> _Content:
        content = cls()
        content.append(text, text if searchable else None)
        return content


class _Piece:
    def __init__(
        self,
        *,
        suffix: str | None,
        role: Role,
        content: _Content,
        calls: list[ToolCallActivity] | None = None,
        results: list[ToolResultActivity] | None = None,
    ) -> None:
        self.suffix = suffix
        self.role = role
        self.content = content
        self.calls = calls or []
        self.results = results or []
        self.model: str | None = None


class _ToolState:
    def __init__(self, record: dict[str, Any]) -> None:
        time = record.get("time")
        self.start: int | None = None
        self.end: int | None = None
        if time is not None:
            if not isinstance(time, dict):
                raise _invalid("tool state time is not an object")
            self.start = _opt_int(time, "start")
            self.end = _opt_int(time, "end")
        status = record.get("status")
        if "status" in record and not isinstance(status, str):
            raise _invalid("tool state status is not a string")
        # `settled` is the Rust ToolStatus as an is_error tri-state:
        # False for completed, True for error, None for anything else.
        self.settled: bool | None = (
            False if status == "completed" else True if status == "error" else None
        )
        self.input: JSON = record.get("input")
        self.output = record.get("output")
        self.content: list[Any] = _default_list(record, "content")
        self.error = record.get("error")

    def execution(
        self, part_time: tuple[int | None, int | None] | None
    ) -> Execution | None:
        if part_time is not None:
            start, end = part_time
        else:
            start, end = self.start, self.end
        status = (
            "completed"
            if self.settled is False
            else "error"
            if self.settled is True
            else None
        )
        started = start if start is not None and start >= 0 else None
        completed = end if end is not None and end >= 0 else None
        duration = None
        if started is not None and completed is not None:
            duration = completed - started
            if duration < 0:
                duration = None
        execution = Execution(
            status=status,
            duration_ms=duration,
            started_at=started,
            completed_at=completed,
            duration_source="execution_boundaries" if duration is not None else None,
        )
        if (
            status is None
            and duration is None
            and started is None
            and completed is None
        ):
            return None
        return execution

    def result(self) -> tuple[str, bool | None] | None:
        lines: list[str] = []
        if self.output is not None:
            lines.append(_loose_text(self.output))
        for item in self.content:
            record = _object(item)
            kind = record.get("type")
            if not isinstance(kind, str):
                raise _invalid("tool content type is not a string")
            if kind == "text":
                lines.append(_req_str(record, "text"))
            elif kind == "file":
                uri = _req_str(record, "uri")
                name = _opt_str(record, "name")
                lines.append(f"File {name or ''}: {uri}")
        if self.error is not None:
            error = self.error
            if isinstance(error, dict) and isinstance(error.get("message"), str):
                lines.append(error["message"])
            else:
                lines.append(_loose_text(error))
        if self.settled is None and not lines:
            return None
        return "\n".join(lines), self.settled


class _Pieces:
    """Splits a provider message's parts into stored messages."""

    def __init__(self, role: Role) -> None:
        self.role = role
        self.settled: list[_Piece] = []
        self.run: tuple[str, _Content] | None = None
        self.injected = _Content()
        self.named = False

    def _run_content(self, key: str) -> _Content:
        if self.run is None:
            self.run = (key, _Content())
        return self.run[1]

    def _flush(self) -> None:
        if self.run is not None:
            key, content = self.run
            self.run = None
            suffix = f"text:{key}" if self.named else None
            self.named = True
            self.settled.append(_Piece(suffix=suffix, role=self.role, content=content))

    def part(self, key: str, value: Any) -> None:
        record = _object(value)
        kind = record.get("type")
        if not isinstance(kind, str):
            raise _invalid("part type is not a string")
        if kind == "text":
            text = _req_str(record, "text")
            synthetic = _default_bool(record, "synthetic")
            ignored = _default_bool(record, "ignored")
            if (synthetic or ignored) and self.role == "user":
                self.injected.append(text, None)
            else:
                prose = text if not (synthetic or ignored) else None
                self._run_content(key).append(text, prose)
        elif kind == "reasoning":
            text = _req_str(record, "text")
            self._flush()
            if text.strip():
                self.settled.append(
                    _Piece(
                        suffix=f"reasoning:{key}",
                        role="assistant",
                        content=_Content.text(f"[Thinking] {text}", False),
                    )
                )
        elif kind == "tool":
            self._tool(key, record)
        elif kind == "file":
            filename = _opt_str(record, "filename")
            name = _opt_str(record, "name")
            url = _opt_str(record, "url")
            uri = _opt_str(record, "uri")
            content = self._run_content(key)
            content.attachments.append(
                _attachment(
                    filename if filename is not None else name or "file",
                    url if url is not None else uri or "",
                )
            )
            content.append(
                f"File {filename if filename is not None else name or ''}: "
                f"{url if url is not None else uri or ''}",
                None,
            )
        # Any other type is an unknown part: carried, never projected.

    def _tool(self, key: str, record: dict[str, Any]) -> None:
        self._flush()
        part_time: tuple[int | None, int | None] | None = None
        time = record.get("time")
        if time is not None:
            if not isinstance(time, dict):
                raise _invalid("tool part time is not an object")
            part_time = (_opt_int(time, "ran"), _opt_int(time, "completed"))
        call_id = _opt_str(record, "callID")
        if call_id is None:
            call_id = _opt_str(record, "id")
        name = _opt_str(record, "name")
        if name is None:
            name = _opt_str(record, "tool")
        state_record = record.get("state")
        if not isinstance(state_record, dict):
            raise _invalid("tool part state is not an object")
        state = _ToolState(state_record)
        label = name or ""
        if state.input is None:
            text = f"Tool: {label}"
        else:
            text = f"Tool: {label}\n{compact_json(state.input)}"
        call = ToolCallActivity(
            name=name,
            call_id=call_id,
            input=state.input,
            execution=state.execution(part_time),
        )
        self.settled.append(
            _Piece(
                suffix=f"tool:{key}",
                role="assistant",
                content=_Content.text(text, False),
                calls=[call],
            )
        )
        result = state.result()
        if result is not None:
            result_text, is_error = result
            self.settled.append(
                _Piece(
                    suffix=f"result:{key}",
                    role="tool",
                    content=_Content.text(result_text, False),
                    results=[ToolResultActivity(call_id=call_id, is_error=is_error)],
                )
            )

    def finish(self) -> list[_Piece]:
        self._flush()
        if self.injected.canonical:
            self.settled.append(
                _Piece(suffix="synthetic", role="system", content=self.injected)
            )
        return self.settled

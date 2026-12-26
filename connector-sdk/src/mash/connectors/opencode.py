"""OpenCode reader: the native session/project database, both layouts.

A faithful port of the Rust reader in `crates/mash-ingest/src/opencode.rs`
(+ `opencode/reading.rs`, `opencode/stored.rs`, `opencode/limits.rs`),
with the TG-007 fix applied: layout routing is per session *and* guarded
by table presence — a session with no rows in the current layout falls to
the legacy layout only when that layout's tables exist and hold rows for
it, and a session with no rows anywhere is an empty chat, never a reason
to read tables that are not there (the audited Rust reader routes the
empty session to the legacy path and fails the whole source).

One database file is a store holding many session sources. A provider
message holding text, reasoning and tool parts becomes several stored
messages, in the order of its parts.

One approximation, named: the retained-bytes budget adds a fixed allowance
for the Rust ``NormalizedMessage`` struct itself (its exact ``size_of`` is
not observable from here). The input-bytes and record-count budgets, and
the per-content retained accounting, are exact; the struct allowance can
only matter for a session within a few hundred bytes of the 64 MiB cap.
"""

from __future__ import annotations

import base64
import json
import sqlite3
from collections.abc import Iterator
from pathlib import Path
from typing import Any

from mash.connector import (
    JSON,
    Attachment,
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
    source_identity_key,
    stable_id,
    walk_roots,
)
from mash.connectors import dialogue
from mash.connectors.common import (
    MAX_RECORD_BYTES,
    Located,
    compact_json,
    discover_from,
    read_stable,
    sqlite_read_only,
    stamp_session_store,
    with_activity,
)
from mash.connectors.registry import register

PROVIDER = "opencode"
MAX_INPUT_BYTES = 64 * 1024 * 1024
MAX_RETAINED_BYTES = 64 * 1024 * 1024
MAX_RECORDS = 65_536
_STRING_BYTES = 24  # std::mem::size_of::<String>() on the reader's targets
_MESSAGE_BYTES = 256  # size_of::<NormalizedMessage>(), approximated (above)


class _HardError(Exception):
    """A parse failure the Rust reader reports as `failed/read_failed`."""


def _invalid(message: str) -> _HardError:
    return _HardError(message)


# ---------------------------------------------------------------------------
# Discovery: one database file holds many session sources


def _accept(path: Path, explicit: bool) -> bool:
    if path.name == "opencode.db":
        return True
    return explicit and path.suffix == ".db"


def _has_table(connection: sqlite3.Connection, table: str) -> bool:
    row = connection.execute(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?)",
        (table,),
    ).fetchone()
    assert row is not None
    return bool(row[0])


def _exists(connection: sqlite3.Connection, sql: str, key: str) -> bool:
    row = connection.execute(sql, (key,)).fetchone()
    assert row is not None
    return bool(row[0])


def _uses_current(connection: sqlite3.Connection, session: str) -> bool:
    if not _has_table(connection, "session_message"):
        return False
    return _exists(
        connection,
        "SELECT EXISTS(SELECT 1 FROM session_message WHERE session_id=?)",
        session,
    )


def _uses_legacy(connection: sqlite3.Connection, session: str) -> bool:
    if not _has_table(connection, "message"):
        return False
    return _exists(
        connection,
        "SELECT EXISTS(SELECT 1 FROM message WHERE session_id=?)",
        session,
    )


def _session_tables(connection: sqlite3.Connection) -> list[str]:
    return [
        table for table in ("session_v2", "session") if _has_table(connection, table)
    ]


def _enumerate_store(path: Path) -> Iterator[Located]:
    stamp = stamp_session_store(path)
    connection = sqlite_read_only(path)
    try:
        tables = _session_tables(connection)
        if not tables:
            return
        union = " UNION ALL ".join(
            f"SELECT id,time_updated FROM {table}" for table in tables
        )
        rows = connection.execute(
            f"SELECT id, MAX(time_updated) AS time_updated FROM ({union}) "
            "GROUP BY id ORDER BY id"
        ).fetchall()
        for session, activity in rows:
            if not isinstance(session, str) or not session.strip():
                raise _invalid("OpenCode session identity is empty")
            if type(activity) is not int:
                raise _invalid("OpenCode session activity is not an integer")
            activity_ns = activity * 1_000_000
            if activity_ns < 0 or activity_ns >= 2**63:
                raise _invalid("OpenCode session activity is out of range")
            located_stamp = with_activity(stamp, activity_ns)
            yield Located(
                source=located_stamp.source(connector_source_key(path, session)),
                path=path,
                session=session,
                stamp=located_stamp,
            )
    finally:
        connection.close()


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
# Budgets (opencode/limits.rs + the per-content retained counter)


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


# ---------------------------------------------------------------------------
# Strict JSON field access, mirroring the serde structs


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


# ---------------------------------------------------------------------------
# Content and pieces (opencode.rs `Content` / `Pieces`)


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


# ---------------------------------------------------------------------------
# Reading (opencode/reading.rs)


def _session_table(connection: sqlite3.Connection, session: str) -> str | None:
    for table in _session_tables(connection):
        if _exists(
            connection, f"SELECT EXISTS(SELECT 1 FROM {table} WHERE id=?)", session
        ):
            return table
    return None


type _Messages = list[Message | ToolCall | ToolResult]


def _normalize(
    messages: _Messages,
    *,
    identity_key: str,
    row_id: str,
    created: int,
    piece: _Piece,
    budget: _Budget,
) -> None:
    if created < 0:
        raise _invalid("invalid OpenCode message timestamp")
    canonical = "\n".join(piece.content.canonical)
    if not canonical.strip():
        return
    visible = dialogue.visible(piece.role, "\n".join(piece.content.prose))
    identity = [PROVIDER, identity_key, row_id]
    if piece.suffix is not None:
        identity.append(piece.suffix)
    message_id = stable_id("message", identity)
    budget.retain(
        _MESSAGE_BYTES
        + len(message_id.encode())
        + len(canonical.encode())
        + (len(canonical.encode()) if piece.calls else 0)
        + len(visible.encode())
    )
    messages.append(
        Message(
            id=message_id,
            role=piece.role,
            text=canonical,
            dialogue_text=visible,
            at=created,
            model=piece.model,
            tool_calls=piece.calls,
            tool_results=piece.results,
            attachments=piece.content.attachments,
        )
    )


def _current(
    connection: sqlite3.Connection,
    *,
    identity_key: str,
    session: str,
    budget: _Budget,
) -> _Messages:
    rows = connection.execute(
        "SELECT id,type,time_created,data,"
        "length(CAST(data AS BLOB)) AS bytes,"
        "length(CAST(data AS BLOB))+length(CAST(id AS BLOB))"
        "+length(CAST(type AS BLOB)) AS input_bytes "
        "FROM session_message WHERE session_id=? ORDER BY seq,id",
        (session,),
    ).fetchall()
    apart = _has_table(connection, "session_part")
    messages: _Messages = []
    for row_id, kind, created, data, byte_count, input_bytes in rows:
        if type(input_bytes) is not int:
            raise _invalid("OpenCode message row has an unmeasurable size")
        budget.read(input_bytes)
        if not isinstance(row_id, str) or not isinstance(kind, str):
            raise _invalid("OpenCode message row has a non-text identity")
        if type(created) is not int:
            raise _invalid("OpenCode message row has a non-integer timestamp")
        if kind in ("agent-switched", "model-switched"):
            continue
        if kind == "user":
            record = _object(_bounded_json(data, byte_count))
            content = _Content.text(_req_str(record, "text"), True)
            for file in _default_list(record, "files"):
                file_record = _object(file)
                uri = _opt_str(file_record, "uri")
                if uri is None:
                    continue
                name = _opt_str(file_record, "name")
                description = _opt_str(file_record, "description")
                content.attachments.append(_attachment(name or "file", uri))
                content.append(f"File {name or ''}: {uri}\n{description or ''}", None)
            pieces = [_Piece(suffix=None, role="user", content=content)]
        elif kind == "assistant":
            record = _object(_bounded_json(data, byte_count))
            model = record.get("model")
            model_id: str | None = None
            if model is not None:
                model_id = _req_str(_object(model), "id")
            parts = list(_default_list(record, "content"))
            if apart:
                stored = connection.execute(
                    "SELECT data,length(CAST(data AS BLOB)) AS bytes "
                    "FROM session_part WHERE message_id=? ORDER BY ordinal",
                    (row_id,),
                ).fetchall()
                for part_data, part_bytes in stored:
                    budget.read(part_bytes)
                    parts.append(_bounded_json(part_data, part_bytes))
            pieces_builder = _Pieces("assistant")
            for index, part in enumerate(parts):
                pieces_builder.part(str(index), part)
            pieces = pieces_builder.finish()
            for piece in pieces:
                if piece.role == "assistant":
                    piece.model = model_id
        elif kind in ("synthetic", "system"):
            record = _object(_bounded_json(data, byte_count))
            pieces = [
                _Piece(
                    suffix=None,
                    role="system",
                    content=_Content.text(_req_str(record, "text"), False),
                )
            ]
        elif kind == "shell":
            record = _object(_bounded_json(data, byte_count))
            text = (
                f"Command: {_req_str(record, 'command')}\n{_req_str(record, 'output')}"
            )
            pieces = [
                _Piece(
                    suffix=None,
                    role="tool",
                    content=_Content.text(text, False),
                )
            ]
        elif kind == "compaction":
            record = _object(_bounded_json(data, byte_count))
            text = f"Compaction: {_req_str(record, 'summary')}"
            recent = _opt_str(record, "recent")
            if recent is not None:
                text += f"\n{recent}"
            pieces = [
                _Piece(
                    suffix=None,
                    role="system",
                    content=_Content.text(text, False),
                )
            ]
        else:
            continue
        for piece in pieces:
            _normalize(
                messages,
                identity_key=identity_key,
                row_id=row_id,
                created=created,
                piece=piece,
                budget=budget,
            )
    return messages


def _legacy(
    connection: sqlite3.Connection,
    *,
    identity_key: str,
    session: str,
    budget: _Budget,
) -> _Messages:
    rows = connection.execute(
        "SELECT id,time_created,data,length(CAST(data AS BLOB)) AS bytes,"
        "length(CAST(data AS BLOB))+length(CAST(id AS BLOB)) AS input_bytes "
        "FROM message WHERE session_id=? ORDER BY time_created,id",
        (session,),
    ).fetchall()
    messages: _Messages = []
    for row_id, created, data, byte_count, input_bytes in rows:
        if type(input_bytes) is not int:
            raise _invalid("OpenCode message row has an unmeasurable size")
        budget.read(input_bytes)
        if not isinstance(row_id, str):
            raise _invalid("OpenCode message row has a non-text identity")
        if type(created) is not int:
            raise _invalid("OpenCode message row has a non-integer timestamp")
        record = _object(_bounded_json(data, byte_count))
        role = _req_str(record, "role")
        if role not in ("user", "assistant", "system", "developer", "tool"):
            # The Rust Role also carries arbitrary strings (Role::Other);
            # the SDK's Role cannot, so such a message fails the read here
            # rather than being silently re-labelled.
            raise _invalid(f"unsupported OpenCode legacy role {role!r}")
        model_id = _opt_str(record, "modelID") if role == "assistant" else None
        pieces_builder = _Pieces(role)  # type: ignore[arg-type]
        fragments = connection.execute(
            "SELECT id,data,length(CAST(data AS BLOB)) AS bytes FROM part "
            "WHERE message_id=? AND session_id=? ORDER BY id",
            (row_id, session),
        ).fetchall()
        for part_id, part_data, part_bytes in fragments:
            budget.read(part_bytes)
            if not isinstance(part_id, str):
                raise _invalid("OpenCode part row has a non-text identity")
            pieces_builder.part(part_id, _bounded_json(part_data, part_bytes))
        for piece in pieces_builder.finish():
            if piece.role == "assistant":
                piece.model = model_id
            _normalize(
                messages,
                identity_key=identity_key,
                row_id=row_id,
                created=created,
                piece=piece,
                budget=budget,
            )
    return messages


def _parse(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    session = located.session
    if session is None:
        raise _invalid("OpenCode requires a session identity")
    path = located.path
    identity_key = source_identity_key(path, session)
    connection = sqlite_read_only(path)
    try:
        table = _session_table(connection, session)
        if table is None:
            raise _invalid("OpenCode session disappeared; retry index")
        budget = _Budget()
        row = connection.execute(
            "SELECT COALESCE(length(CAST(s.title AS BLOB)),0)"
            "+COALESCE(length(CAST(s.directory AS BLOB)),0)"
            "+COALESCE(length(CAST(p.worktree AS BLOB)),0)"
            "+COALESCE(length(CAST(p.vcs AS BLOB)),0) "
            f"FROM {table} s JOIN project p ON p.id=s.project_id WHERE s.id=?",
            (session,),
        ).fetchone()
        if row is None:
            raise _invalid("OpenCode session disappeared; retry index")
        metadata_bytes = row[0]
        if type(metadata_bytes) is not int:
            raise _invalid("OpenCode session metadata is not measurable")
        if metadata_bytes > MAX_RECORD_BYTES:
            raise _invalid("OpenCode session exceeds the ingestion memory limit")
        budget.read(metadata_bytes)
        row = connection.execute(
            "SELECT s.title,s.directory,p.worktree,p.vcs,"
            f"s.time_created,s.time_updated FROM {table} s "
            "JOIN project p ON p.id=s.project_id WHERE s.id=?",
            (session,),
        ).fetchone()
        if row is None:
            raise _invalid("OpenCode session disappeared; retry index")
        title, directory, worktree, vcs, created_at, updated_at = row
        if title is not None and not isinstance(title, str):
            raise _invalid("OpenCode session title is not text")
        if not isinstance(directory, str):
            raise _invalid("OpenCode session directory is not text")
        if type(created_at) is not int or type(updated_at) is not int:
            raise _invalid("OpenCode session timestamp is not an integer")
        if created_at < 0 or updated_at < 0:
            raise _invalid("invalid OpenCode session timestamp")
        repository: str | None = None
        if vcs == "git":
            if not isinstance(worktree, str):
                raise _invalid("OpenCode project worktree is not text")
            repository = worktree
        if _uses_current(connection, session):
            messages = _current(
                connection,
                identity_key=identity_key,
                session=session,
                budget=budget,
            )
        elif _uses_legacy(connection, session):
            messages = _legacy(
                connection,
                identity_key=identity_key,
                session=session,
                budget=budget,
            )
        else:
            messages: _Messages = []
    finally:
        connection.close()
    chat = Chat(
        id=stable_id("conversation", [PROVIDER, identity_key]),
        title=title if title is not None and title.strip() else None,
        project=directory if directory != "" else None,
        repository=repository,
        started_at=created_at,
        updated_at=updated_at,
        messages=messages,
    )
    return chat, ReadDiagnostics()


register(
    "opencode",
    module="mash.connectors.opencode",
    rust_provider="opencode",
)


if __name__ == "__main__":
    main()

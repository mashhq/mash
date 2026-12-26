"""Opencode read layer split from opencode for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

import sqlite3

from mash.connector import (
    Message,
    ToolCall,
    ToolResult,
)
from mash.connector.foundation import (
    stable_id,
)
from mash.connectors import dialogue

from .opencode_pieces import (
    _attachment,
    _bounded_json,
    _Budget,
    _Content,
    _default_list,
    _invalid,
    _object,
    _opt_str,
    _Piece,
    _Pieces,
    _req_str,
)

PROVIDER = "opencode"

_MESSAGE_BYTES = 256  # size_of::<NormalizedMessage>(), approximated (above)

type _Messages = list[Message | ToolCall | ToolResult]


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


def _session_table(connection: sqlite3.Connection, session: str) -> str | None:
    for table in _session_tables(connection):
        if _exists(
            connection, f"SELECT EXISTS(SELECT 1 FROM {table} WHERE id=?)", session
        ):
            return table
    return None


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

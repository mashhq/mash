"""Codex store fields layer split from codex_store for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

import json
import sqlite3
from typing import Any

from blake3 import blake3

from mash.connectors.common import (
    MAX_RECORD_BYTES,
    compact_json,
)

_ABSENT: Any = object()


class _HardError(Exception):
    """A parse failure the Rust reader reports as `failed/read_failed`."""


def _invalid(message: str) -> _HardError:
    return _HardError(f"Codex paginated history: {message}")


def _parse_json(data: bytes, limit: int) -> Any:
    if len(data) > limit:
        raise _invalid("provider record exceeds the ingestion limit")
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
    remaining = 65_536
    stack: list[tuple[Any, int]] = [(value, 1)]
    while stack:
        node, depth = stack.pop()
        if depth > 128:
            raise _invalid("provider JSON exceeds the structural ingestion limit")
        remaining -= 1
        if remaining < 0:
            raise _invalid("provider JSON exceeds the structural ingestion limit")
        if isinstance(node, dict):
            for _key, item in node.items():
                remaining -= 1
                if remaining < 0:
                    raise _invalid(
                        "provider JSON exceeds the structural ingestion limit"
                    )
                stack.append((item, depth + 1))
        elif isinstance(node, list):
            stack.extend((item, depth + 1) for item in node)


def _req_dict(value: Any, what: str) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise _invalid(f"{what} is not an object")
    return value


def _req_str(record: dict[str, Any], key: str, what: str) -> str:
    value = record.get(key, _ABSENT)
    if not isinstance(value, str):
        raise _invalid(f"{what} field {key} is not a string")
    return value


def _opt_str(record: dict[str, Any], key: str, what: str) -> str | None:
    value = record.get(key)
    if value is None:
        return None
    if not isinstance(value, str):
        raise _invalid(f"{what} field {key} is not a string")
    return value


def _opt_int(record: dict[str, Any], key: str, what: str) -> int | None:
    value = record.get(key)
    if value is None:
        return None
    if type(value) is not int:
        raise _invalid(f"{what} field {key} is not an integer")
    return value


def _req_int(record: dict[str, Any], key: str, what: str) -> int:
    value = record.get(key, _ABSENT)
    if type(value) is not int:
        raise _invalid(f"{what} field {key} is not an integer")
    return value  # type: ignore[return-value]


def _str_list(record: dict[str, Any], key: str, what: str) -> list[str]:
    value = record.get(key, [])
    if not isinstance(value, list) or any(not isinstance(item, str) for item in value):
        raise _invalid(f"{what} field {key} is not a string list")
    return value


class _Raw:
    """A pre-rendered JSON fragment (a nested struct's canonical form)."""

    def __init__(self, text: str) -> None:
        self.text = text


def _dump_value(value: Any) -> str:
    if isinstance(value, _Raw):
        return value.text
    return compact_json(value)


def _dump_struct(pairs: list[tuple[str, Any]]) -> str:
    return (
        "{"
        + ",".join(
            f"{json.dumps(key, ensure_ascii=False)}:{_dump_value(value)}"
            for key, value in pairs
        )
        + "}"
    )


class _Meta:
    def __init__(self, row: tuple[Any, ...], mode: str) -> None:
        (
            title,
            cwd,
            repository,
            created,
            updated,
            rollout,
            created_ms,
            updated_ms,
            source,
        ) = row
        if not isinstance(title, str) or not isinstance(cwd, str):
            raise _invalid("thread metadata text is missing")
        if repository is not None and not isinstance(repository, str):
            raise _invalid("thread metadata repository is not text")
        if type(created) is not int or type(updated) is not int:
            raise _invalid("thread metadata timestamps are missing")
        if not isinstance(rollout, str) or not isinstance(source, str):
            raise _invalid("thread metadata rollout or source is not text")
        self.title = title
        self.cwd = cwd
        self.repository = repository
        self.created = created
        self.updated = updated
        self.rollout = rollout
        self.created_ms = bool(created_ms)
        self.updated_ms = bool(updated_ms)
        self.source = source
        self.mode = mode


def _metadata(connection: sqlite3.Connection, thread_id: str) -> _Meta:
    has_source = connection.execute(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('threads') WHERE name='source')"
    ).fetchone()[0]
    column = "source" if has_source else "NULL"
    row = connection.execute(
        "SELECT length(CAST(title AS BLOB))+length(CAST(cwd AS BLOB))"
        "+COALESCE(length(CAST(git_origin_url AS BLOB)),0)"
        "+length(CAST(rollout_path AS BLOB))"
        f"+COALESCE(length(CAST({column} AS BLOB)),0),history_mode "
        "FROM threads WHERE id=?",
        (thread_id,),
    ).fetchone()
    if row is None:
        raise _invalid(
            "thread metadata is missing; retry after Codex finishes migration"
        )
    total, mode = row
    if type(total) is not int:
        raise _invalid("thread metadata is incomplete")
    if total > MAX_RECORD_BYTES:
        raise _invalid("thread metadata exceeds the ingestion limit")
    if mode not in ("legacy", "paginated"):
        raise _invalid("unsupported history mode; source selection is unverified")
    full = connection.execute(
        "SELECT title,cwd,git_origin_url,"
        "COALESCE(created_at_ms,created_at*1000),"
        "COALESCE(updated_at_ms,updated_at*1000),rollout_path,"
        "created_at_ms IS NOT NULL,updated_at_ms IS NOT NULL,"
        f"COALESCE(CAST({column} AS TEXT),'') FROM threads WHERE id=?",
        (thread_id,),
    ).fetchone()
    return _Meta(full, mode)


class _Stored:
    def __init__(self, total: int, counters: list[int] | None) -> None:
        self.bytes = total
        self.counters = counters


def _stored(
    history: sqlite3.Connection, thread: str | None
) -> list[tuple[str, _Stored]]:
    tracked = history.execute(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('thread_items') "
        "WHERE name='updated_at_ordinal')"
    ).fetchone()[0]
    updated = "updated_at_ordinal" if tracked else "0"
    filter_sql = "WHERE thread_id=?1" if thread is not None else ""
    rows = history.execute(
        "WITH history AS ("
        "SELECT thread_id,length(CAST(item_json AS BLOB)) AS bytes,"
        f"rollout_ordinal AS ordinal,{updated} AS updated,0 AS realtime "
        f"FROM thread_items {filter_sql} "
        "UNION ALL SELECT thread_id,length(CAST(item_json AS BLOB)),"
        "rollout_ordinal,0,1 "
        f"FROM thread_realtime_items {filter_sql}) "
        "SELECT thread_id,SUM(bytes),COUNT(*),SUM(realtime),MAX(ordinal),"
        "MAX(updated),SUM(updated) FROM history GROUP BY thread_id "
        "ORDER BY thread_id",
        (thread,) if thread is not None else (),
    ).fetchall()
    result: list[tuple[str, _Stored]] = []
    for thread_id, total, count, realtime, max_ord, max_upd, sum_upd in rows:
        if not isinstance(thread_id, str) or type(total) is not int:
            raise _invalid("stored thread accounting is incomplete")
        counters = None
        if tracked:
            counters = [count, realtime, max_ord, max_upd, sum_upd]
            if any(type(value) is not int for value in counters):
                raise _invalid("stored thread counters are incomplete")
        result.append((thread_id, _Stored(total, counters)))
    return result


def _content_token(stored: _Stored, meta: _Meta) -> tuple[int, str] | None:
    """codex_store::content: the SessionContent token, when counters exist."""

    if stored.counters is None:
        return None
    digest = blake3()
    for value in [stored.bytes, meta.created, meta.updated, *stored.counters]:
        digest.update(value.to_bytes(8, "little", signed=True))
    digest.update(
        bytes(
            [
                1 if meta.created_ms else 0,
                1 if meta.updated_ms else 0,
                1 if meta.repository is not None else 0,
            ]
        )
    )
    for text in (
        meta.title,
        meta.cwd,
        meta.repository or "",
        meta.rollout,
        meta.source,
    ):
        encoded = text.encode()
        digest.update(len(encoded).to_bytes(8, "little"))
        digest.update(encoded)
    return stored.bytes, f"thread:{digest.hexdigest()}"

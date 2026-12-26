"""Antigravity reader: native per-chat SQLite snapshots with protobuf steps.

A faithful port of the Rust reader in `crates/mash-ingest/src/antigravity.rs`
(+ `antigravity/store.rs`, `wire.rs`, `proto.rs`, `history.rs`,
`outcome.rs`, `metadata.rs`, and the shared `native.rs`), with the TG-006
fix applied: trajectory source 17 (the Antigravity CLI) is dialogue-bearing
in `interactive`, alongside CascadeClient (1) and GeminiApp (21); the
audited Rust reader does not know 17 and projects no dialogue for CLI
trajectories.

One database file is one conversation (a "cascade"); the file's stem must
equal the cascade identity inside it. Steps are protobuf messages bounded
by the reader's byte and field budgets before anything is allocated, and
each tool step's outcome text is extracted by field-number paths through
its type-specific body.

Two approximations, named: the retained-replay accounting uses string
lengths where Rust uses string capacities (capacities are at least the
lengths, so the port can only trip the 32 MiB cap later, never earlier),
and the tool-activity retained size is estimated from field lengths.
Both can only matter within a hair of the cap.
"""

from __future__ import annotations

import sqlite3
from collections.abc import Iterator
from pathlib import Path
from typing import Any
from urllib.parse import unquote, urlparse

from mash.connector import (
    Chat,
    Message,
    ReadDiagnostics,
    Source,
    ToolCall,
    ToolResult,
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
    FingerprintMemo,
    Located,
    discover_from,
    read_stable,
    sqlite_immutable,
    sqlite_read_only,
    stamp_session_store,
)
from mash.connectors.registry import register

from .antigravity_parts import (
    PROVIDER,
    _Metadata,
    _normalize_step,
)
from .antigravity_proto import (
    _NESTED,
    _FieldBudget,
    _Fields,
    _HardError,
    _inspect,
    _invalid,
    _parse_fields,
    _timestamp,
    _Unsupported,
)
from .antigravity_steps import (
    _outcome,
    _Root,
    _wire_step,
)
from .enrichment import enrich

MAX_BLOB_BYTES = 8 * 1024 * 1024
READ_BUDGET_BYTES = 64 * 1024 * 1024
MAX_STEPS = 65_536

KIND_UNSPECIFIED = 0
# Trajectory sources whose cascades hold the person's own dialogue (the
# TG-006 fix adds the CLI's 17).


# ---------------------------------------------------------------------------
# Protobuf wire layer (prost's decoding rules for the pinned descriptors)
#
# A parsed message is a list of (tag, wire, value) in wire order: value is
# an int for varint/fixed fields and bytes for length-delimited ones.
# Singular message fields merge across occurrences (prost semantics), so
# their bytes are concatenated before interpretation; singular scalars and
# strings take the last occurrence; oneof variants take the last occurrence
# across the whole variant set.


# ---------------------------------------------------------------------------
# wire::inspect — bound the structure before anything is allocated


for _tag in (1, 4, 8, 13, 20, 24, 32):
    _NESTED[("step-metadata", _tag)] = "leaf"


# ---------------------------------------------------------------------------
# The pinned descriptors, interpreted (proto.rs + native.rs)


# ---------------------------------------------------------------------------
# outcome.rs — where each tool step type records its result


# kind -> (body field, text paths, error paths, failed paths)


# ---------------------------------------------------------------------------
# The store (store.rs)


class _Store:
    def __init__(self, connection: sqlite3.Connection) -> None:
        self.connection = connection
        self.bytes = READ_BUDGET_BYTES
        self.fields = _FieldBudget()

    @classmethod
    def open(cls, path: Path) -> _Store:
        connection, version = cls._connect(path)
        if version not in (0, 1):
            connection.close()
            raise _Unsupported(f"unsupported native database version {version}")
        row = cls._query(connection, "steps")
        if row is None or not str(row[0]).lower() == "integer":
            raise _invalid("unsupported native step table")
        return cls(connection)

    @staticmethod
    def _query(connection: sqlite3.Connection, table: str) -> Any:
        try:
            return connection.execute(
                f"SELECT type FROM pragma_table_info('{table}') "
                "WHERE name='idx' AND pk=1"
            ).fetchone()
        except sqlite3.Error as error:
            raise _invalid("unsupported native step table") from error

    @classmethod
    def _connect(cls, path: Path) -> tuple[sqlite3.Connection, int]:
        try:
            connection = sqlite_read_only(path)
            version = connection.execute("PRAGMA user_version").fetchone()
            if version is None:
                raise sqlite3.Error("no user_version")
            return connection, int(version[0])
        except (sqlite3.Error, ValueError, TypeError):
            pass
        if Path(f"{path}-wal").exists() or Path(f"{path}-journal").exists():
            raise _Unsupported("unreadable native database")
        try:
            connection = sqlite_immutable(path)
            version = connection.execute("PRAGMA user_version").fetchone()
            if version is None:
                raise sqlite3.Error("no user_version")
            return connection, int(version[0])
        except (sqlite3.Error, ValueError, TypeError) as error:
            raise _Unsupported("unreadable native database") from error

    def root(self) -> _Root:
        try:
            rows = self.connection.execute(
                "SELECT CASE WHEN typeof(trajectory_id)='text' "
                "AND length(CAST(trajectory_id AS BLOB))<=1024 "
                "THEN trajectory_id END AS trajectory, "
                "CASE WHEN typeof(cascade_id)='text' "
                "AND length(CAST(cascade_id AS BLOB))<=1024 "
                "THEN cascade_id END AS cascade, "
                "trajectory_type AS kind, source FROM trajectory_meta LIMIT 2"
            ).fetchall()
        except sqlite3.Error as error:
            raise _HardError(str(error)) from error
        if not rows:
            raise _invalid("missing trajectory identity")
        trajectory, cascade, kind, source = rows[0]
        if not isinstance(trajectory, str):
            raise _invalid("invalid trajectory identity")
        if not isinstance(cascade, str):
            raise _invalid("invalid cascade identity")
        if type(kind) is not int or type(source) is not int:
            raise _HardError("trajectory kind/source are not integers")
        if not trajectory.strip() or not cascade.strip() or len(rows) > 1:
            raise _invalid("ambiguous or empty trajectory identity")
        return _Root(trajectory, cascade, kind, source)

    def metadata(self) -> _Fields:
        try:
            row = self.connection.execute(
                "SELECT CASE WHEN typeof(data)='blob' AND length(data)<=8388608 "
                "THEN data END FROM trajectory_metadata_blob WHERE id='main'"
            ).fetchone()
        except sqlite3.Error as error:
            raise _HardError(str(error)) from error
        data = row[0] if row is not None else None
        if not isinstance(data, bytes):
            raise _invalid("missing or oversized trajectory metadata")
        self.bytes -= len(data)
        if self.bytes < 0:
            raise _invalid("history read budget exceeded")
        _inspect(data, "metadata", self.fields)
        return _parse_fields(data)

    def close(self) -> None:
        self.connection.close()


# ---------------------------------------------------------------------------
# Discovery: one database file is one cascade source


def _accept(path: Path, explicit: bool) -> bool:
    return path.suffix == ".db"


_CASCADE_FACTS: FingerprintMemo[str] = FingerprintMemo()


def _enumerate_store(path: Path) -> Located:
    stamp = stamp_session_store(path)
    session = _CASCADE_FACTS.get(path, stamp)
    if session is None:
        try:
            store = _Store.open(path)
        except _Unsupported:
            stem = path.stem
            if not stem.strip():
                raise _invalid(
                    "native database filename is not a cascade identity"
                ) from None
            session = stem
        else:
            try:
                root = store.root()
            finally:
                store.close()
            if path.stem != root.cascade:
                raise _invalid("filename and cascade identity disagree")
            session = root.cascade
        _CASCADE_FACTS.put(path, stamp, session)
    return Located(
        source=stamp.source(connector_source_key(path, session)),
        path=path,
        session=session,
        stamp=stamp,
    )


def _enumerate(roots: tuple[Path, ...]) -> Iterator[Located | SourceProblem]:
    for item in walk_roots(roots, _accept):
        if isinstance(item, SourceProblem):
            yield item
            continue
        yield _enumerate_store(item)


def discover(roots: tuple[Path, ...]) -> tuple[list[Source], bool]:
    return discover_from(_enumerate, roots)


def read(
    roots: tuple[Path, ...], source: Source
) -> tuple[Source, Chat | None, ReadDiagnostics]:
    return read_stable(_enumerate, _parse, roots, source)


def main() -> None:
    serve(discover, enrich(read, "antigravity"), read_batch=True, read_current=True)


# ---------------------------------------------------------------------------
# Metadata interpretation (proto::Metadata + native::location)


def _file_uri_path(uri: str) -> str | None:
    try:
        parsed = urlparse(uri)
    except ValueError:
        return None
    if parsed.scheme != "file":
        return None
    if parsed.netloc not in ("", "localhost"):
        return None
    try:
        path = unquote(parsed.path, errors="strict")
    except (UnicodeDecodeError, ValueError):
        return None
    if not path.startswith("/"):
        return None
    return path


def _location(values: Iterator[str]) -> str | None:
    paths: set[str] = set()
    for value in values:
        if not value:
            continue
        path = _file_uri_path(value)
        if path is None:
            return None
        paths.add(path)
    return paths.pop() if len(paths) == 1 else None


# ---------------------------------------------------------------------------
# history.rs — steps become messages


# ---------------------------------------------------------------------------
# parse (antigravity.rs::parse)


def _parse(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    path = located.path
    try:
        store = _Store.open(path)
    except _Unsupported:
        diagnostics = ReadDiagnostics(
            malformed_records=0,
            first_record_issue={
                "provider": PROVIDER,
                "source": str(path),
                "line": 0,
                "column": 0,
                "category": "unsupported-format",
            },
        )
        return None, diagnostics
    try:
        root = store.root()
        if path.stem != root.cascade:
            raise _invalid("filename and cascade identity disagree")
        if located.session != root.cascade:
            raise _invalid("logical cascade identity changed")
        metadata = _Metadata(store.metadata())
        created_at = metadata.created_at
        updated_at = created_at
        messages: list[Message | ToolCall | ToolResult] = []
        retained = 0
        rows = store.connection.execute(
            "SELECT idx,step_type,status,step_format,"
            "length(step_payload)+coalesce(length(metadata),0) AS bytes,"
            "CASE WHEN typeof(metadata)='blob' AND length(metadata)<=8388608 "
            "AND length(step_payload)+length(metadata)<=?1 "
            "THEN metadata END AS metadata,"
            "CASE WHEN typeof(step_payload)='blob' "
            "AND length(step_payload)<=8388608 "
            "AND length(step_payload)+coalesce(length(metadata),0)<=?1 "
            "THEN step_payload END AS payload "
            "FROM steps ORDER BY idx LIMIT 65537",
            (store.bytes,),
        ).fetchall()
        previous: int | None = None
        count = 0
        for idx, step_type, status, step_format, size, sql_metadata, payload in rows:
            count += 1
            if count > MAX_STEPS:
                raise _invalid("too many native steps")
            if (
                type(idx) is not int
                or idx < 0
                or (previous is not None and idx <= previous)
            ):
                raise _invalid("invalid native step index")
            previous = idx
            if step_format != 0:
                raise _invalid("unsupported native step format")
            if type(size) is not int or size < 0:
                raise _invalid("invalid step byte length")
            store.bytes -= size
            if store.bytes < 0:
                raise _invalid("history exceeds 64 MiB read budget")
            if not isinstance(payload, bytes):
                raise _invalid("missing, non-BLOB or oversized native step")
            step = _wire_step(payload, sql_metadata, store.fields)
            if step.kind != step_type or step.status != status:
                raise _invalid("SQL and protobuf step headers disagree")
            outcome = _outcome(step.kind, payload, store.fields)
            step_created = _timestamp(
                step.metadata.created_at if step.metadata is not None else None
            )
            # Option::max: None is below every timestamp.
            if updated_at is None:
                updated_at = step_created
            elif step_created is not None:
                updated_at = max(updated_at, step_created)
            retained = _normalize_step(
                root=root,
                metadata=metadata,
                index=idx,
                step=step,
                outcome=outcome,
                messages=messages,
                retained=retained,
            )
    finally:
        store.close()
    title: str | None = None
    for message in messages:
        if isinstance(message, Message) and message.role == "user":
            title = dialogue.title(message.dialogue_text or "")
            if title is not None:
                break
    chat = Chat(
        id=stable_id("session", [PROVIDER, root.cascade]),
        title=title,
        project=_location(
            iter([w[0] for w in metadata.workspaces] + list(metadata.workspace_uris))
        ),
        repository=_location(iter([w[1] for w in metadata.workspaces])),
        started_at=created_at,
        updated_at=updated_at,
        messages=messages,
    )
    return chat, ReadDiagnostics()


register(
    "antigravity",
    module="mash.connectors.antigravity",
    rust_provider="antigravity",
)


if __name__ == "__main__":
    main()

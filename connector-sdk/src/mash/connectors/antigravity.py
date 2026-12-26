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

import json
import sqlite3
from collections.abc import Iterator
from pathlib import Path
from typing import Any
from urllib.parse import unquote, urlparse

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
    Located,
    compact_json,
    discover_from,
    proto_timestamp_ms,
    read_stable,
    sqlite_immutable,
    sqlite_read_only,
    stamp_session_store,
)
from mash.connectors.registry import register

PROVIDER = "antigravity"
MAX_BLOB_BYTES = 8 * 1024 * 1024
READ_BUDGET_BYTES = 64 * 1024 * 1024
FIELD_BUDGET = 65_536
MAX_STEPS = 65_536
RETAINED_LIMIT = 32 * 1024 * 1024

KIND_UNSPECIFIED = 0
KIND_USER = 14
KIND_ASSISTANT = 15
KIND_GENERIC = 132
STATUS_DONE = 3
STATUS_ERROR = 7
SOURCE_MODEL = 2
SOURCE_USER_EXPLICIT = 4
# Trajectory sources whose cascades hold the person's own dialogue (the
# TG-006 fix adds the CLI's 17).
_INTERACTIVE_SOURCES = frozenset({1, 17, 21})
TRAJECTORY_KIND_CASCADE = 4


class _HardError(Exception):
    """A parse failure the Rust reader reports as `failed/read_failed`."""


def _invalid(message: str) -> _HardError:
    return _HardError(f"Antigravity: {message}")


class _Unsupported(Exception):
    """A snapshot this reader cannot decode; it rejects only its own source."""


# ---------------------------------------------------------------------------
# Protobuf wire layer (prost's decoding rules for the pinned descriptors)
#
# A parsed message is a list of (tag, wire, value) in wire order: value is
# an int for varint/fixed fields and bytes for length-delimited ones.
# Singular message fields merge across occurrences (prost semantics), so
# their bytes are concatenated before interpretation; singular scalars and
# strings take the last occurrence; oneof variants take the last occurrence
# across the whole variant set.

type _Field = tuple[int, int, int | bytes]
type _Fields = list[_Field]

_WIRE_VARINT = 0
_WIRE_FIXED64 = 1
_WIRE_LENGTH = 2
_WIRE_GROUP_START = 3
_WIRE_GROUP_END = 4
_WIRE_FIXED32 = 5


def _varint(data: bytes, index: int) -> tuple[int, int]:
    result = 0
    shift = 0
    while True:
        if index >= len(data) or shift >= 70:
            raise _invalid("invalid protobuf varint")
        byte = data[index]
        index += 1
        result |= (byte & 0x7F) << shift
        if not byte & 0x80:
            return result, index
        shift += 7
        if shift >= 70:
            raise _invalid("invalid protobuf varint")


def _skip(data: bytes, index: int, wire: int) -> int:
    """Skip one field value, prost `skip_field` semantics (groups included)."""

    if wire == _WIRE_VARINT:
        _, index = _varint(data, index)
        return index
    if wire == _WIRE_FIXED64:
        end = index + 8
    elif wire == _WIRE_FIXED32:
        end = index + 4
    elif wire == _WIRE_LENGTH:
        size, index = _varint(data, index)
        end = index + size
    elif wire == _WIRE_GROUP_START:
        while True:
            if index >= len(data):
                raise _invalid("truncated protobuf group")
            key, index = _varint(data, index)
            tag, inner_wire = key >> 3, key & 7
            if tag == 0 or inner_wire > 5:
                raise _invalid("invalid protobuf key")
            if inner_wire == _WIRE_GROUP_END:
                return index
            index = _skip(data, index, inner_wire)
    else:
        raise _invalid("invalid protobuf wire type")
    if end > len(data):
        raise _invalid("truncated protobuf field")
    return end


def _parse_fields(data: bytes) -> _Fields:
    fields: _Fields = []
    index = 0
    while index < len(data):
        key, index = _varint(data, index)
        tag, wire = key >> 3, key & 7
        if tag == 0 or wire > 5 or wire == _WIRE_GROUP_END:
            raise _invalid("invalid protobuf key")
        if wire == _WIRE_VARINT:
            value, index = _varint(data, index)
            fields.append((tag, wire, value))
        elif wire == _WIRE_LENGTH:
            size, index = _varint(data, index)
            end = index + size
            if end > len(data):
                raise _invalid("truncated protobuf message")
            fields.append((tag, wire, data[index:end]))
            index = end
        elif wire in (_WIRE_FIXED64, _WIRE_FIXED32):
            size = 8 if wire == _WIRE_FIXED64 else 4
            end = index + size
            if end > len(data):
                raise _invalid("truncated protobuf field")
            fields.append((tag, wire, int.from_bytes(data[index:end], "little")))
            index = end
        else:  # a group: capture its raw span by skipping it
            end = _skip(data, index, wire)
            fields.append((tag, wire, data[index:end]))
            index = end
    return fields


def _occurrences(fields: _Fields, tag: int, wire: int) -> list[int | bytes]:
    return [value for found, kind, value in fields if found == tag and kind == wire]


def _last(fields: _Fields, tag: int, wire: int) -> int | bytes | None:
    values = _occurrences(fields, tag, wire)
    if not values:
        # A field present with the wrong wire type is a decode error in
        # prost, not an absent field.
        if any(found == tag for found, _, _ in fields):
            raise _invalid("invalid native message wire type")
        return None
    return values[-1]


def _as_i64(value: int) -> int:
    value &= (1 << 64) - 1
    return value - (1 << 64) if value >= 1 << 63 else value


def _as_i32(value: int) -> int:
    value &= (1 << 32) - 1
    return value - (1 << 32) if value >= 1 << 31 else value


def _enum(fields: _Fields, tag: int) -> int:
    """An enumeration field as prost stores it: the raw i32.

    Unknown values are NOT a decode error (the Rust Step carries them and
    `Kind::try_from` simply does not match), so no validity check applies.
    """

    value = _last(fields, tag, _WIRE_VARINT)
    if value is None:
        return 0
    assert isinstance(value, int)
    return _as_i32(value)


def _int32(fields: _Fields, tag: int) -> int:
    value = _last(fields, tag, _WIRE_VARINT)
    if value is None:
        return 0
    assert isinstance(value, int)
    return _as_i32(value)


def _uint32(fields: _Fields, tag: int) -> int:
    value = _last(fields, tag, _WIRE_VARINT)
    if value is None:
        return 0
    assert isinstance(value, int)
    return value & (1 << 32) - 1


def _string(fields: _Fields, tag: int) -> str:
    value = _last(fields, tag, _WIRE_LENGTH)
    if value is None:
        return ""
    assert isinstance(value, bytes)
    try:
        return value.decode("utf-8")
    except UnicodeDecodeError as error:
        raise _invalid("invalid native string") from error


def _strings(fields: _Fields, tag: int) -> list[str]:
    out: list[str] = []
    for value in _occurrences(fields, tag, _WIRE_LENGTH):
        assert isinstance(value, bytes)
        try:
            out.append(value.decode("utf-8"))
        except UnicodeDecodeError as error:
            raise _invalid("invalid native string") from error
    if len(out) != sum(1 for found, _, _ in fields if found == tag):
        raise _invalid("invalid native message wire type")
    return out


def _message(fields: _Fields, tag: int) -> _Fields | None:
    """A singular message field, merged across occurrences; None if absent."""

    values = _occurrences(fields, tag, _WIRE_LENGTH)
    if not values:
        if any(found == tag for found, _, _ in fields):
            raise _invalid("invalid native message wire type")
        return None
    merged = b"".join(value for value in values if isinstance(value, bytes))
    return _parse_fields(merged)


def _messages(fields: _Fields, tag: int) -> list[_Fields]:
    out: list[_Fields] = []
    for value in _occurrences(fields, tag, _WIRE_LENGTH):
        assert isinstance(value, bytes)
        out.append(_parse_fields(value))
    if len(out) != sum(1 for found, _, _ in fields if found == tag):
        raise _invalid("invalid native message wire type")
    return out


# ---------------------------------------------------------------------------
# wire::inspect — bound the structure before anything is allocated


_NESTED: dict[tuple[str, int], str] = {
    ("step", 5): "step-metadata",
    ("step", 19): "user",
    ("step", 20): "assistant",
    ("assistant", 7): "leaf",
    ("user", 3): "item",
    ("item", 2): "scope",
    ("scope", 11): "leaf",
    ("metadata", 1): "leaf",
    ("metadata", 2): "leaf",
    ("metadata", 8): "leaf",
}
for _tag in (1, 4, 8, 13, 20, 24, 32):
    _NESTED[("step-metadata", _tag)] = "leaf"


class _FieldBudget:
    def __init__(self) -> None:
        self.remaining = FIELD_BUDGET

    def spend(self, count: int = 1) -> None:
        self.remaining -= count
        if self.remaining < 0:
            raise _invalid("protobuf field limit exceeded")


def _inspect(data: bytes, shape: str, budget: _FieldBudget) -> None:
    index = 0
    while index < len(data):
        key, index = _varint(data, index)
        tag, wire = key >> 3, key & 7
        if tag == 0 or wire > 5 or wire == _WIRE_GROUP_END:
            raise _invalid("invalid protobuf key")
        # An assistant's scalar fields allocate nothing per occurrence;
        # only its repeated tool calls count against the limit.
        if shape != "assistant" or tag == 7:
            budget.spend()
        nested = _NESTED.get((shape, tag))
        if nested is not None:
            if wire != _WIRE_LENGTH:
                raise _invalid("invalid native message wire type")
            size, index = _varint(data, index)
            end = index + size
            if end > len(data):
                raise _invalid("truncated protobuf message")
            _inspect(data[index:end], nested, budget)
            index = end
        else:
            index = _skip(data, index, wire)


# ---------------------------------------------------------------------------
# The pinned descriptors, interpreted (proto.rs + native.rs)


def _timestamp(fields: _Fields | None) -> int | None:
    """`native::timestamp`: validated protobuf time to epoch milliseconds."""

    if fields is None:
        return None
    seconds = _last(fields, 1, _WIRE_VARINT)
    nanos = _last(fields, 2, _WIRE_VARINT)
    seconds = _as_i64(seconds) if isinstance(seconds, int) else 0
    nanos = _as_i32(nanos) if isinstance(nanos, int) else 0
    return proto_timestamp_ms(seconds, nanos)


class _ToolCall:
    def __init__(self, fields: _Fields) -> None:
        self.id = _string(fields, 1)
        self.name = _string(fields, 2)
        self.arguments_json = _string(fields, 3)


class _Origin:
    def __init__(self, fields: _Fields) -> None:
        self.trajectory = _string(fields, 1)
        self.step = _uint32(fields, 2)
        self.cascade = _string(fields, 4)


class _StepMetadata:
    def __init__(self, fields: _Fields) -> None:
        self.created_at = _message(fields, 1)
        self.started_at = _message(fields, 32)
        self.completed_at = _message(fields, 8)
        self.generator_model = _int32(fields, 11)
        self.source = _enum(fields, 3)
        tool_call = _message(fields, 4)
        self.tool_call = _ToolCall(tool_call) if tool_call is not None else None
        origin = _message(fields, 20)
        self.origin = _Origin(origin) if origin is not None else None
        self.requested: tuple[str, int] | None = None
        requested = _message(fields, 13)
        if requested is not None:
            # A oneof: the last variant occurrence in wire order wins.
            for tag, wire, value in requested:
                if wire == _WIRE_VARINT and tag in (1, 2):
                    assert isinstance(value, int)
                    kind = "model" if tag == 1 else "alias"
                    self.requested = (kind, _as_i32(value))
        info = _message(fields, 24)
        self.model_name: str | None = None
        self.chat_model_name: str | None = None
        if info is not None:
            self.model_name = _string(info, 8)
            self.chat_model_name = _string(info, 12)


class _Step:
    def __init__(self, fields: _Fields) -> None:
        self.kind = _enum(fields, 1)
        self.status = _enum(fields, 4)
        metadata = _message(fields, 5)
        self.metadata = _StepMetadata(metadata) if metadata is not None else None
        self.user = _message(fields, 19)
        self.assistant = _message(fields, 20)


def _wire_step(
    payload: bytes, sql_metadata: bytes | None, budget: _FieldBudget
) -> _Step:
    _inspect(payload, "step", budget)
    fields = _parse_fields(payload)
    singles: set[int] = set()
    embedded: bytes | None = None
    for tag, wire, value in fields:
        if tag in (1, 4, 5, 19, 20, 140):
            if tag in singles:
                raise _invalid("duplicate native step field")
            singles.add(tag)
        if tag == 5:
            if wire != _WIRE_LENGTH or not isinstance(value, bytes):
                raise _invalid("invalid metadata length")
            embedded = value
    if embedded != sql_metadata:
        raise _invalid("SQL and protobuf metadata disagree")
    return _Step(fields)


# ---------------------------------------------------------------------------
# outcome.rs — where each tool step type records its result


type _Path = tuple[int, ...]

# kind -> (body field, text paths, error paths, failed paths)
_LAYOUTS: dict[
    int, tuple[int, tuple[_Path, ...], tuple[_Path, ...], tuple[_Path, ...]]
] = {
    132: (140, ((2, 1),), (), ()),
    8: (14, ((4,), (9,)), (), ()),
    9: (15, ((2,), (3, 1)), (), ((4,),)),
    7: (13, ((3,),), ((5,),), ()),
    25: (34, ((11,), (14,)), ((8,),), ()),
    47: (58, ((7,), (9,)), (), ()),
    21: (28, ((21, 1), (21, 2), (4,), (5,)), (), ((6,), (14,))),
    28: (37, ((9,), (12,), (3,), (4,)), (), ((5,),)),
    100: (113, ((8, 1), (8, 2)), (), ((10,), (4,))),
    65: (77, ((3,),), (), ()),
    112: (127, ((3,),), ((4,),), ((2,),)),
    57: (68, ((3,),), (), ((4,),)),
    38: (47, ((3,),), (), ((7,),)),
    51: (62, ((3, 1),), (), ()),
    52: (63, ((3, 2, 1),), (), ()),
    31: (40, ((2, 2), (2, 7)), (), ((5,),)),
    32: (41, ((4, 2),), (), ()),
    33: (42, ((5,),), (), ()),
    122: (136, ((6,),), (), ()),
    85: (97, ((2,),), (), ()),
    61: (73, ((8,), (11,)), (), ((4,),)),
    67: (79, ((2, 2),), (), ()),
    68: (80, ((3,),), (), ()),
    66: (78, ((3, 1, 3),), (), ()),
    123: (137, ((5,),), (), ()),
    124: (138, ((4,),), (), ()),
    56: (67, ((9,),), (), ((3,),)),
    64: (76, ((8,),), (), ((4,),)),
    79: (91, ((7,),), (), ((4,),)),
    96: (109, ((7,),), (), ((4,),)),
    74: (86, ((7,),), (), ()),
    75: (87, ((7,),), (), ()),
    76: (88, ((7,),), (), ()),
    77: (89, ((5,),), (), ()),
    78: (90, ((5,),), (), ()),
    80: (92, ((4,),), (), ()),
    88: (101, ((8,),), (), ()),
    113: (125, ((7,),), (), ()),
    120: (134, ((4,),), (), ()),
    121: (135, ((4,),), (), ()),
    125: (139, ((3,),), (), ()),
    129: (144, ((3, 1),), (), ()),
    134: (150, ((3, 3, 4),), ((3, 4), (3, 3, 7)), ()),
    93: (106, ((3,),), ((1,),), ()),
    94: (107, ((2,),), ((1,),), ()),
    95: (108, ((3,),), ((2,),), ()),
    114: (126, ((2,),), ((3,),), ((1,),)),
    135: (151, ((4,),), ((1,),), ()),
    137: (153, ((5,),), ((4,),), ()),
}


def _walk(data: bytes, path: _Path, visit: Any) -> None:
    """Visit every value at `path` under `data`, in stored order."""

    if not path:
        return
    field, rest = path[0], path[1:]
    for tag, wire, value in _parse_fields(data):
        if tag != field:
            continue
        if wire == _WIRE_LENGTH and isinstance(value, bytes):
            if not rest:
                visit(value)
            else:
                _walk(value, rest, visit)
        elif wire == _WIRE_VARINT and not rest:
            visit(value)


def _single(data: bytes, field: int) -> bytes | None:
    found: list[bytes] = []

    def visit(value: Any) -> None:
        if isinstance(value, bytes):
            if found:
                raise _invalid("duplicate native step field")
            found.append(value)

    _walk(data, (field,), visit)
    return found[0] if found else None


def _collect_text(lines: list[str], budget: _FieldBudget) -> Any:
    def visit(value: Any) -> None:
        if isinstance(value, bytes):
            budget.spend()
            try:
                lines.append(value.decode("utf-8"))
            except UnicodeDecodeError as error:
                raise _invalid("invalid tool result text") from error

    return visit


def _first_text(
    data: bytes, candidates: tuple[_Path, ...], budget: _FieldBudget
) -> str | None:
    for path in candidates:
        lines: list[str] = []
        _walk(data, path, _collect_text(lines, budget))
        text = "\n".join(lines)
        if text.strip():
            return text
    return None


def _flagged(data: bytes, flags: tuple[_Path, ...]) -> bool:
    found = False
    for path in flags:

        def visit(value: Any) -> None:
            nonlocal found
            if isinstance(value, int) and value != 0:
                found = True

        _walk(data, path, visit)
    return found


class _Outcome:
    def __init__(self, text: str, failed: bool) -> None:
        self.text = text
        self.failed = failed


def _outcome(kind: int, payload: bytes, budget: _FieldBudget) -> _Outcome | None:
    layout = _LAYOUTS.get(kind)
    if layout is None:
        return None
    body_field, text_paths, error_paths, failed_paths = layout
    body = _single(payload, body_field) or b""
    error = _first_text(body, error_paths, budget)
    failed = error is not None or _flagged(body, failed_paths)
    text = _first_text(body, text_paths, budget) or error
    if text is None:
        details = _single(payload, 31)
        text = (
            _first_text(details, ((9,), (1,), (2,)), budget)
            if details is not None
            else None
        ) or ""
    return _Outcome(text, failed)


# ---------------------------------------------------------------------------
# The store (store.rs)


class _Root:
    def __init__(self, trajectory: str, cascade: str, kind: int, source: int) -> None:
        self.trajectory = trajectory
        self.cascade = cascade
        self.kind = kind
        self.source = source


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


def _enumerate_store(path: Path) -> Located:
    stamp = stamp_session_store(path)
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
    serve(discover, read, read_batch=True, read_current=True)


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


class _Metadata:
    def __init__(self, fields: _Fields) -> None:
        self.workspaces: list[tuple[str, str]] = []
        for workspace in _messages(fields, 1):
            self.workspaces.append((_string(workspace, 1), _string(workspace, 2)))
        self.created_at = _timestamp(_message(fields, 2))
        self.workspace_uris = _strings(fields, 7)
        self.subagent = _message(fields, 8) is not None


def _model(metadata: _StepMetadata | None) -> tuple[str | None, str | None]:
    """metadata.rs: (observed, requested) model attribution."""

    if metadata is None:
        return None, None
    observed: str | None = None
    if metadata.chat_model_name:
        observed = metadata.chat_model_name
    elif metadata.model_name:
        observed = metadata.model_name
    if observed is None and metadata.generator_model > 0:
        observed = f"antigravity:model:{metadata.generator_model}"
    requested: str | None = None
    if metadata.requested is not None:
        kind, value = metadata.requested
        if value > 0:
            requested = f"antigravity:{kind}:{value}"
    return observed, requested


# ---------------------------------------------------------------------------
# history.rs — steps become messages


def _present(value: str) -> str | None:
    return value if value else None


class _Part:
    def __init__(
        self,
        *,
        suffix: str | None,
        role: Role,
        content: str,
        prose: str | None,
        calls: list[ToolCallActivity] | None = None,
        results: list[ToolResultActivity] | None = None,
    ) -> None:
        self.suffix = suffix
        self.role = role
        self.content = content
        self.prose = prose
        self.calls = calls or []
        self.results = results or []
        self.model: str | None = None
        self.model_requested: str | None = None


def _user_part(fields: _Fields) -> _Part:
    response = _string(fields, 2)
    items = _messages(fields, 3)
    if response:
        prose = response
    else:
        prose = "".join(_string(item, 1) for item in items)
        if not prose:
            prose = _string(fields, 1)
    content = prose
    for item in items:
        scope = _message(item, 2)
        if scope is None:
            continue
        block = _message(scope, 11)
        if block is None:
            continue
        block_content = _string(block, 1)
        if block_content:
            content += f"\n{_string(block, 3)}\n{block_content}"
    return _Part(suffix=None, role="user", content=content, prose=prose)


def _call_part(position: int, call: _ToolCall) -> _Part:
    name = _present(call.name)
    input_value: Any = None
    if _present(call.arguments_json) is not None:
        try:
            input_value = json.loads(
                call.arguments_json,
                parse_constant=lambda value: (_ for _ in ()).throw(ValueError(value)),
            )
        except ValueError:
            input_value = call.arguments_json
    content = f"Tool: {name or 'unknown'}"
    if _present(call.arguments_json) is not None:
        content += f"\n{call.arguments_json}"
    return _Part(
        suffix=f"tool:{position}",
        role="assistant",
        content=content,
        prose=None,
        calls=[
            ToolCallActivity(name=name, call_id=_present(call.id), input=input_value)
        ],
    )


def _assistant_parts(fields: _Fields) -> list[_Part]:
    parts: list[_Part] = []
    thinking = _string(fields, 3)
    if not thinking.strip():
        thinking = _string(fields, 16)
    if thinking.strip():
        parts.append(
            _Part(
                suffix="reasoning",
                role="assistant",
                content=f"[Thinking] {thinking}",
                prose=None,
            )
        )
    modified = _string(fields, 8)
    response = _string(fields, 1)
    reply = modified if modified else response
    parts.append(_Part(suffix=None, role="assistant", content=reply, prose=reply))
    for position, call_fields in enumerate(_messages(fields, 7)):
        parts.append(_call_part(position, _ToolCall(call_fields)))
    return parts


def _result_part(
    step: _Step, outcome: _Outcome, metadata: _StepMetadata | None
) -> _Part:
    if outcome.failed:
        is_error: bool | None = True
    elif step.status == STATUS_DONE:
        is_error = False
    elif step.status == STATUS_ERROR:
        is_error = True
    else:
        is_error = None
    call_id: str | None = None
    if metadata is not None and metadata.tool_call is not None:
        call_id = _present(metadata.tool_call.id)
    return _Part(
        suffix=None,
        role="tool",
        content=outcome.text,
        prose=None,
        results=[ToolResultActivity(call_id=call_id, is_error=is_error)],
    )


def _normalize_step(
    *,
    root: _Root,
    metadata: _Metadata,
    index: int,
    step: _Step,
    outcome: _Outcome | None,
    messages: list[Message | ToolCall | ToolResult],
    retained: int,
) -> int:
    kind = step.kind
    if kind == KIND_USER and step.user is None:
        raise _invalid("missing native dialogue payload")
    if kind == KIND_ASSISTANT and step.assistant is None:
        raise _invalid("missing native dialogue payload")
    if step.user is not None and (step.assistant is not None or kind != KIND_USER):
        raise _invalid("native step type and dialogue payload disagree")
    if step.assistant is not None and kind != KIND_ASSISTANT:
        raise _invalid("native step type and dialogue payload disagree")
    answered = step.metadata.tool_call if step.metadata is not None else None
    if step.user is not None:
        parts = [_user_part(step.user)]
    elif step.assistant is not None:
        parts = _assistant_parts(step.assistant)
    elif outcome is not None and (kind == KIND_GENERIC or answered is not None):
        parts = [_result_part(step, outcome, step.metadata)]
    else:
        parts = []
    origin = step.metadata.origin if step.metadata is not None else None
    copied = origin is not None and (
        origin.trajectory != root.trajectory
        or origin.cascade != root.cascade
        or origin.step != index
    )
    shown = (
        root.kind == TRAJECTORY_KIND_CASCADE
        and root.source in _INTERACTIVE_SOURCES
        and not metadata.subagent
        and not copied
        and step.status == STATUS_DONE
    )
    created_at = _timestamp(
        step.metadata.created_at if step.metadata is not None else None
    )
    observed, requested = _model(step.metadata)
    for part in parts:
        if not part.content.strip():
            continue
        author = SOURCE_USER_EXPLICIT if part.role == "user" else SOURCE_MODEL
        visible = shown and step.metadata is not None and step.metadata.source == author
        if part.prose is not None and visible:
            projection = dialogue.visible(part.role, part.prose).strip()
        else:
            projection = ""
        identity = [PROVIDER, root.cascade, root.trajectory, str(index)]
        if part.suffix is not None:
            identity.append(part.suffix)
        if part.role == "assistant":
            part.model = observed
            part.model_requested = requested
        results: list[ToolResultActivity] = []
        for result in part.results:
            execution: Execution | None = None
            if step.metadata is not None:
                status: str | None = None
                if result.is_error is True:
                    status = "error"
                elif step.status == STATUS_DONE:
                    status = "completed"
                elif step.status == STATUS_ERROR:
                    status = "error"
                started = _timestamp(step.metadata.started_at)
                completed = _timestamp(step.metadata.completed_at)
                s = started if started is not None and started >= 0 else None
                c = completed if completed is not None and completed >= 0 else None
                duration = None
                if s is not None and c is not None and c - s >= 0:
                    duration = c - s
                if (
                    status is not None
                    or s is not None
                    or c is not None
                    or duration is not None
                ):
                    execution = Execution(
                        status=status,
                        duration_ms=duration,
                        started_at=s,
                        completed_at=c,
                        duration_source=(
                            "execution_boundaries" if duration is not None else None
                        ),
                    )
            results.append(
                ToolResultActivity(
                    call_id=result.call_id,
                    is_error=result.is_error,
                    execution=execution,
                )
            )
        message = Message(
            id=stable_id("message", identity),
            role=part.role,
            text=part.content,
            dialogue_text=projection,
            at=created_at,
            model=part.model,
            model_requested=part.model_requested,
            tool_calls=part.calls,
            tool_results=results,
        )
        retained += (
            len(part.content.encode())
            + len(projection.encode())
            + _activity_size(part)
            + 512
        )
        if retained > RETAINED_LIMIT:
            raise _invalid("history exceeds retained replay limit")
        messages.append(message)
    return retained


def _activity_size(part: _Part) -> int:
    size = 0
    for call in part.calls:
        size += 128
        size += len((call.name or "").encode())
        size += len((call.call_id or "").encode())
        if call.input is not None:
            size += len(compact_json(call.input).encode())
    for result in part.results:
        size += 64 + len((result.call_id or "").encode())
    return size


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

"""Shared machinery for the built-in Python connectors.

Everything here mirrors a named piece of the Rust ingest crate so the Python
readers can be held to byte-level parity with the baseline they replace:

* :class:`WireStamp` — ``discovery.rs`` ``SourceStamp`` checkpoint semantics
  (the wire ``revision`` is the checkpoint fingerprint, or the session
  content token where a connector sets one);
* :func:`parse_rfc3339_ms` — ``jiff`` RFC 3339 parsing as the JSONL readers
  use it (a timestamp without an offset is not a timestamp);
* :func:`sqlite_read_only` / :func:`sqlite_immutable` — ``sqlite_source.rs``
  open modes;
* :func:`read_stable` — ``parse_source_with_retries``: stamp, parse,
  re-stamp, and only publish when the two stamps agree;
* :func:`compact_json` — the ``Display`` form of a ``serde_json::Value``
  (the workspace does not enable ``preserve_order``, so object keys render
  in the ``BTreeMap`` sorted order);
* :func:`serde_json_error` — the first error of serde's validity parse
  (``from_str::<IgnoredAny>``), with serde's byte column and category, for
  the ``RecordIssue::json`` diagnostics the JSONL readers record.
"""

from __future__ import annotations

import json
import re
import sqlite3
from collections.abc import Callable, Iterator
from dataclasses import dataclass, field
from datetime import UTC, datetime, timedelta, timezone
from pathlib import Path

from blake3 import blake3

from mash.connector import ReadDiagnostics, Source
from mash.connector.foundation import SourceProblem

from .serde_scan import serde_json_error as serde_json_error

MAX_RECORD_BYTES = 8 * 1024 * 1024
EPOCH = datetime(1970, 1, 1, tzinfo=UTC)
_ONE_MS = timedelta(milliseconds=1)


@dataclass(frozen=True, kw_only=True)
class Dependency:
    """A file whose state folds into a source stamp (``source::Dependency``)."""

    path: Path
    optional: bool = False


@dataclass(frozen=True, kw_only=True)
class WireStamp:
    """A source stamp with the Rust checkpoint semantics.

    ``fingerprint`` is the wire revision for file and session sources alike;
    a connector with a session content token overrides the checkpoint with
    ``(content_bytes, content_token)`` at Source construction time.
    """

    size_bytes: int
    modified_ns: int
    fingerprint: str = ""
    activity_ns: int | None = None
    content_bytes: int | None = None
    content_token: str | None = None

    def checkpoint(self) -> tuple[int, str]:
        if self.content_token is not None:
            assert self.content_bytes is not None
            return self.content_bytes, self.content_token
        return self.size_bytes, self.fingerprint

    def source(self, key: str) -> Source:
        size, revision = self.checkpoint()
        return Source(
            key=key,
            revision=revision,
            size_bytes=size,
            activity_ns=self.activity_ns
            if self.activity_ns is not None
            else self.modified_ns,
        )


def _file_meta(path: Path) -> tuple[int, int]:
    metadata = path.stat()
    return metadata.st_size, metadata.st_mtime_ns


def stamp_plain_file(path: Path) -> WireStamp:
    """``SourceStamp::file``: size + mtime, empty fingerprint."""

    size, modified_ns = _file_meta(path)
    return WireStamp(size_bytes=size, modified_ns=modified_ns)


def stamp_session_store(path: Path) -> WireStamp:
    """``source_stamp_for`` for a session inside a shared store.

    The fingerprint hashes the main file's (size, mtime) and the WAL's
    (presence byte, then size, mtime when present); size and mtime are the
    sum / max of the two.
    """

    size, modified_ns = _file_meta(path)
    wal = Path(f"{path}-wal")
    digest = blake3()
    digest.update(b"\x01")
    digest.update(size.to_bytes(8, "little", signed=True))
    digest.update(modified_ns.to_bytes(8, "little", signed=True))
    total_size = size
    max_modified = modified_ns
    if wal.exists():
        wal_size, wal_modified = _file_meta(wal)
        digest.update(b"\x01")
        digest.update(wal_size.to_bytes(8, "little", signed=True))
        digest.update(wal_modified.to_bytes(8, "little", signed=True))
        total_size += wal_size
        max_modified = max(max_modified, wal_modified)
    else:
        digest.update(b"\x00")
    return WireStamp(
        size_bytes=total_size,
        modified_ns=max_modified,
        fingerprint=digest.hexdigest(),
    )


class FingerprintMemo[T]:
    """Store-derived enumeration facts, cached by stamp fingerprint.

    ``read_stable`` re-enumerates for every read (locate, then verify),
    and enumerating a store family opens each database to learn its
    session identities, so reading N sources from one root cost N
    enumerations of N stores. The stamp fingerprint is the stability
    token the protocol already trusts: while it is unchanged, the
    facts an earlier enumeration read from the store are the facts a
    fresh open would read, so they are served from this cache instead.
    A changed store fingerprints differently and is opened again.
    Bounded: the cache clears itself rather than grow past the limit.
    """

    def __init__(self, limit: int = 1024) -> None:
        self._limit = limit
        self._facts: dict[tuple[str, str], T] = {}

    def get(self, path: Path, stamp: WireStamp) -> T | None:
        if not stamp.fingerprint:
            return None
        return self._facts.get((str(path), stamp.fingerprint))

    def put(self, path: Path, stamp: WireStamp, fact: T) -> None:
        if not stamp.fingerprint:
            return
        if len(self._facts) >= self._limit:
            self._facts.clear()
        self._facts[(str(path), stamp.fingerprint)] = fact


def fold_dependencies(
    stamp: WireStamp, dependencies: tuple[Dependency, ...]
) -> WireStamp:
    """``SourceStamp::include_dependencies``: fold dependency files in."""

    if not dependencies:
        return stamp
    digest = blake3()
    digest.update(stamp.fingerprint.encode())
    size = stamp.size_bytes
    modified_ns = stamp.modified_ns
    for dependency in dependencies:
        name = str(dependency.path).encode()
        digest.update(len(name).to_bytes(8, "little"))
        digest.update(name)
        if dependency.optional:
            digest.update(b"optional-dependency")
            exists = dependency.path.exists()
            digest.update(bytes([1 if exists else 0]))
            if not exists:
                continue
        dep_size, dep_modified = _file_meta(dependency.path)
        digest.update(dep_size.to_bytes(8, "little", signed=True))
        digest.update(dep_modified.to_bytes(8, "little", signed=True))
        size += dep_size
        modified_ns = max(modified_ns, dep_modified)
    return WireStamp(
        size_bytes=size,
        modified_ns=modified_ns,
        fingerprint=digest.hexdigest(),
        activity_ns=stamp.activity_ns,
        content_bytes=stamp.content_bytes,
        content_token=stamp.content_token,
    )


def with_activity(stamp: WireStamp, activity_ns: int) -> WireStamp:
    return WireStamp(
        size_bytes=stamp.size_bytes,
        modified_ns=stamp.modified_ns,
        fingerprint=stamp.fingerprint,
        activity_ns=activity_ns,
        content_bytes=stamp.content_bytes,
        content_token=stamp.content_token,
    )


_RFC3339 = re.compile(
    r"^(\d{4})-(\d{2})-(\d{2})[Tt ]"
    r"(\d{2}):(\d{2}):(\d{2})"
    r"(?:\.(\d+))?"
    r"([Zz]|([+-])(\d{2}):(\d{2}))$"
)


def parse_rfc3339_ms(value: object) -> int | None:
    """Parse an RFC 3339 timestamp to epoch milliseconds.

    Mirrors the JSONL readers' ``jiff`` behaviour: anything that is not a
    string with a full date, time, and UTC offset is not a timestamp.
    """

    if not isinstance(value, str):
        return None
    match = _RFC3339.match(value)
    if match is None:
        return None
    year, month, day, hour, minute, second = (
        int(match.group(index)) for index in range(1, 7)
    )
    fraction = match.group(7) or ""
    microsecond = int((fraction + "000000")[:6]) if fraction else 0
    if match.group(8) in ("Z", "z"):
        offset = UTC
    else:
        sign = 1 if match.group(9) == "+" else -1
        offset = timezone(
            sign * timedelta(hours=int(match.group(10)), minutes=int(match.group(11)))
        )
    try:
        moment = datetime(
            year, month, day, hour, minute, second, microsecond, tzinfo=offset
        )
    except ValueError:
        return None
    return (moment - EPOCH) // _ONE_MS


def proto_timestamp_ms(seconds: int, nanos: int) -> int | None:
    """Native protobuf timestamps, range-validated as the Rust readers do."""

    if not 0 <= seconds <= 253_402_300_799 or not 0 <= nanos < 1_000_000_000:
        return None
    return seconds * 1000 + nanos // 1_000_000


def _sqlite_uri(path: Path, query: str) -> str:
    # The Rust opener %-escapes exactly these three characters for its URIs.
    escaped = str(path).replace("%", "%25").replace("?", "%3F").replace("#", "%23")
    return f"file:{escaped}?{query}"


def sqlite_read_only(path: Path) -> sqlite3.Connection:
    """``sqlite_source::open``: read-only, snapshot transaction, 5 s busy."""

    connection = sqlite3.connect(_sqlite_uri(path, "mode=ro"), uri=True)
    connection.execute("PRAGMA busy_timeout = 5000")
    connection.execute("PRAGMA query_only = ON")
    connection.execute("BEGIN")
    return connection


def sqlite_immutable(path: Path) -> sqlite3.Connection:
    """``sqlite_source::open_immutable``: only legal with no WAL/journal."""

    connection = sqlite3.connect(_sqlite_uri(path, "immutable=1"), uri=True)
    connection.execute("PRAGMA busy_timeout = 5000")
    connection.execute("PRAGMA query_only = ON")
    connection.execute("BEGIN")
    return connection


def has_sidecar(path: Path, suffix: str) -> bool:
    return Path(f"{path}{suffix}").exists()


def compact_json(value: object) -> str:
    """Render a decoded JSON value the way ``serde_json::Value`` displays it.

    Compact separators, no ASCII escaping, keys sorted: the Rust readers
    embed tool arguments in message text via ``Value``'s ``Display``, and
    without ``preserve_order`` that order is the sorted ``BTreeMap`` order.
    (Kept on stdlib ``json`` rather than ``orjson``: ``orjson`` cannot sort
    keys of mappings decoded by the stdlib parser in place, and this renders
    values a foreign toolchain produced.)
    """

    return json.dumps(
        value,
        ensure_ascii=False,
        allow_nan=False,
        separators=(",", ":"),
        sort_keys=True,
    )


def iter_json_lines(path: Path) -> Iterator[tuple[int, bytes]]:
    """Yield ``(line_number, raw_line)`` for each line of a JSONL file.

    Line numbers are one-based. A trailing unterminated segment is yielded
    as a final line; connectors that read through the Rust prefix capture
    (Claude, Codex) exclude it themselves via :func:`complete_json_lines`.
    """

    with path.open("rb") as stream:
        for number, raw in enumerate(stream, start=1):
            yield number, raw.rstrip(b"\r\n")


def complete_json_lines(path: Path) -> Iterator[tuple[int, bytes]]:
    """Yield lines of a prefix-captured file: a partial tail is held apart.

    Mirrors the Rust prefix capture for Claude/Codex file sources: when the
    file does not end with a newline, the segment after the last newline is
    not part of this read.
    """

    data = path.read_bytes()
    if data and not data.endswith(b"\n"):
        last = data.rfind(b"\n")
        data = data[: last + 1] if last != -1 else b""
    for number, raw in enumerate(data.split(b"\n"), start=1):
        if raw == b"" and number > 1:
            continue
        if raw:
            yield number, raw.rstrip(b"\r")


@dataclass(kw_only=True)
class Located:
    """A discovered source and everything its reader needs to parse it."""

    source: Source
    path: Path
    session: str | None = None
    stamp: WireStamp
    extra: dict[str, object] = field(default_factory=dict)


type Enumerate = Callable[[tuple[Path, ...]], Iterator[Located | SourceProblem]]
type Parse = Callable[[Located], tuple[object, ReadDiagnostics]]


def discover_from(enumerate_sources: Enumerate, roots: tuple[Path, ...]):
    """Adapt an enumerator to the SDK ``serve`` discovery signature."""

    sources: list[Source] = []
    complete = True
    for item in enumerate_sources(roots):
        if isinstance(item, SourceProblem):
            complete = False
        else:
            sources.append(item.source)
    return sources, complete


def read_stable(
    enumerate_sources: Enumerate,
    parse: Parse,
    roots: tuple[Path, ...],
    offered: Source,
    *,
    attempts: int = 8,
):
    """``parse_source_with_retries`` over an enumerator + parser pair.

    Re-enumerates to locate the offered source, parses it, then
    re-enumerates to verify the stamp did not move; only ``SourceChanged``
    outcomes retry, up to ``attempts`` times. Returns the SDK read triple.
    """

    current: Source | None = None
    for _ in range(attempts):
        located: Located | None = None
        for item in enumerate_sources(roots):
            if not isinstance(item, SourceProblem) and item.source.key == offered.key:
                located = item
                break
        if located is None:
            # The source vanished between scan and read. Report a changed
            # revision so the serve loop answers source_changed, as the
            # Rust reader does when its stamp fails on a missing file.
            changed = Source(
                key=offered.key,
                revision=f"changed:{offered.revision}",
                size_bytes=offered.size_bytes,
                activity_ns=offered.activity_ns,
            )
            return changed, None, ReadDiagnostics()
        current = located.source
        if current != offered:
            return current, None, ReadDiagnostics()
        chat, diagnostics = parse(located)
        after: Located | None = None
        for item in enumerate_sources(roots):
            if not isinstance(item, SourceProblem) and item.source.key == offered.key:
                after = item
                break
        if after is not None and after.source == current:
            return current, chat, diagnostics
        if after is not None:
            current = after.source
    assert current is not None
    return current, None, ReadDiagnostics()

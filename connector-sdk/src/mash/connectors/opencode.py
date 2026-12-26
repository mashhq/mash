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

from collections.abc import Iterator
from pathlib import Path

from mash.connector import (
    Chat,
    ReadDiagnostics,
    Source,
    serve,
)
from mash.connector.foundation import (
    SourceProblem,
    connector_source_key,
    source_identity_key,
    stable_id,
    walk_roots,
)
from mash.connectors.common import (
    MAX_RECORD_BYTES,
    Located,
    discover_from,
    read_stable,
    sqlite_read_only,
    stamp_session_store,
    with_activity,
)
from mash.connectors.registry import register

from .enrichment import enrich
from .opencode_pieces import (
    _Budget,
    _invalid,
)
from .opencode_read import (
    PROVIDER,
    _current,
    _legacy,
    _Messages,
    _session_table,
    _session_tables,
    _uses_current,
    _uses_legacy,
)

# ---------------------------------------------------------------------------
# Discovery: one database file holds many session sources


def _accept(path: Path, explicit: bool) -> bool:
    if path.name == "opencode.db":
        return True
    return explicit and path.suffix == ".db"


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
    serve(discover, enrich(read, "opencode"), read_batch=True, read_current=True)


# ---------------------------------------------------------------------------
# Budgets (opencode/limits.rs + the per-content retained counter)


# ---------------------------------------------------------------------------
# Strict JSON field access, mirroring the serde structs


# ---------------------------------------------------------------------------
# Content and pieces (opencode.rs `Content` / `Pieces`)


# ---------------------------------------------------------------------------
# Reading (opencode/reading.rs)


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

"""Copilot Chat reader: VS Code `state.vscdb` catalogs + session transcripts.

A faithful port of the Rust reader in `crates/mash-ingest/src/copilot.rs`
(the `chat` submodule: `chat.rs`, `chat/discovery.rs`, `chat/models.rs`,
`chat/replay.rs`, `chat/metadata.rs`). A `state.vscdb` holds a catalog of
chat sessions; each session's transcript is a JSON snapshot
(`<id>.json`) or an append-only mutation log (`<id>.jsonl`) that replays
into a snapshot. A prompt and the first passage of its reply keep the
identities they have always had; thinking, tool calls, tool results and
uninterpreted parts become their own messages between them.

Hard parse failures raise :class:`_HardError`; through the SDK serve loop
they surface as an incomplete read with no diagnostics — the named SDK
limitation carried in the Stage 1 batch report (the Rust reader reports
them as `failed`/`read_failed`). A mutation log with unreadable lines is
different: interpretation stops at the first bad line and the read reports
diagnostics with no chat, exactly as the Rust `guarded` wrapper does.
"""

from __future__ import annotations

import sqlite3
from collections.abc import Iterator
from pathlib import Path
from typing import Any

from mash.connector import (
    Chat,
    ReadDiagnostics,
    Source,
    serve,
)
from mash.connector.foundation import (
    SourceProblem,
    connector_source_key,
    stable_id,
    walk_roots,
)
from mash.connectors.common import (
    MAX_RECORD_BYTES,
    Dependency,
    FingerprintMemo,
    Located,
    discover_from,
    fold_dependencies,
    read_stable,
    sqlite_read_only,
    stamp_session_store,
    with_activity,
)
from mash.connectors.registry import register

from .copilot_chat_decode import (
    _location,
    _project,
    _read_json_file,
    _Snapshot,
)
from .copilot_chat_fields import (
    _default_bool,
    _invalid,
    _is_int,
    _opt_str,
    _parse_json,
    _req_dict,
    _req_i64,
    _req_str,
)
from .copilot_chat_log import (
    _read_log,
)
from .copilot_chat_reply import _normalize
from .enrichment import enrich

_CATALOG_KEY = "chat.ChatSessionStore.index"


# ---------------------------------------------------------------------------
# Strict JSON decoding, mirroring records::decode + the serde schemas
#
# serde rejects wrong types, missing required fields, out-of-range integers
# and non-finite numbers; records::decode additionally bounds the byte size,
# the node count and the nesting depth before the typed decode runs. The
# helpers below reproduce that contract for the fields the reader consumes.
# Unknown fields are ignored, as they are in the Rust schemas.


# ---------------------------------------------------------------------------
# Catalog (chat/discovery.rs)


class _Entry:
    def __init__(self, raw: dict[str, Any]) -> None:
        self.session_id = _req_str(raw, "sessionId")
        self.title = _req_str(raw, "title")
        self.last_message_date = _req_i64(raw, "lastMessageDate")
        self.working_directory = _opt_str(raw, "workingDirectory")
        self.is_external = _default_bool(raw, "isExternal")
        self.is_empty = _default_bool(raw, "isEmpty")


def _catalog(path: Path) -> dict[str, _Entry] | None:
    """The session catalog of one `state.vscdb`, or None when it has none."""

    try:
        connection = sqlite_read_only(path)
    except sqlite3.Error:
        raise _invalid("cannot open the VS Code state database") from None
    try:
        row = connection.execute(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master "
            "WHERE type='table' AND name='ItemTable')"
        ).fetchone()
        assert row is not None
        if not row[0]:
            return None
        row = connection.execute(
            "SELECT value AS data, length(CAST(value AS BLOB)) AS bytes "
            "FROM ItemTable WHERE key=?",
            (_CATALOG_KEY,),
        ).fetchone()
        if row is None:
            return None
        data, byte_count = row
        if not _is_int(byte_count) or not 0 <= byte_count <= MAX_RECORD_BYTES:
            raise _invalid("provider record exceeds the 8 MiB ingestion limit")
        if isinstance(data, bytes):
            raw = data
        elif isinstance(data, str):
            raw = data.encode("utf-8")
        else:
            raise _invalid("invalid provider JSON schema: catalog")
        catalog = _req_dict(_parse_json(raw), "catalog")
    except sqlite3.Error:
        raise _invalid("cannot read the VS Code state database") from None
    finally:
        connection.close()
    version = catalog.get("version")
    if not _is_int(version):
        raise _invalid("invalid provider JSON schema: catalog version")
    if version != 1:
        raise _invalid("unsupported session catalog version")
    raw_entries = catalog.get("entries")
    if not isinstance(raw_entries, dict):
        raise _invalid("invalid provider JSON schema: catalog entries")
    entries: dict[str, _Entry] = {}
    for session_id, raw_entry in raw_entries.items():
        entry = _Entry(_req_dict(raw_entry, "catalog entry"))
        if not entry.is_external and (
            session_id != entry.session_id
            or not _valid_id(session_id)
            or entry.last_message_date < 0
        ):
            raise _invalid("invalid catalog session identity or timestamp")
        entries[session_id] = entry
    return entries


def _valid_id(session_id: str) -> bool:
    return (
        bool(session_id.strip())
        and session_id not in (".", "..")
        and "/" not in session_id
        and "\\" not in session_id
        and "\0" not in session_id
    )


def _directory(db: Path) -> Path:
    parent = db.parent
    if parent.name == "globalStorage":
        return parent / "emptyWindowChatSessions"
    return parent / "chatSessions"


def _candidates(db: Path, session_id: str) -> list[Path]:
    if not _valid_id(session_id):
        raise _invalid("invalid session filename")
    directory = _directory(db)
    result = [
        directory / f"{session_id}.jsonl",
        directory / f"{session_id}.json",
    ]
    if db.parent.name == "globalStorage":
        user = db.parent.parent
        result.append(
            user
            / "workspaceStorage"
            / "no-workspace"
            / "chatSessions"
            / f"{session_id}.json"
        )
    return result


def _transcript(db: Path, session_id: str) -> Path:
    candidates = _candidates(db, session_id)
    for candidate in candidates:
        if candidate.exists():
            return candidate
    return candidates[1]


# ---------------------------------------------------------------------------
# Discovery: one database holds many chat-session sources


def _accept(path: Path, explicit: bool) -> bool:
    return path.name == "state.vscdb"


_CATALOG_FACTS: FingerprintMemo[dict[str, _Entry]] = FingerprintMemo()


def _enumerate_store(path: Path) -> Iterator[Located]:
    base = stamp_session_store(path)
    entries = _CATALOG_FACTS.get(path, base)
    if entries is None:
        entries = _catalog(path)
        if entries is None:
            return
        _CATALOG_FACTS.put(path, base, entries)
    for session_id in sorted(entries):
        entry = entries[session_id]
        if entry.is_external or entry.is_empty:
            continue
        transcript = _transcript(path, session_id)
        dependencies = [Dependency(path=transcript)]
        for candidate in _candidates(path, session_id):
            if candidate == transcript:
                break
            dependencies.append(Dependency(path=candidate, optional=True))
        dependencies.append(
            Dependency(path=path.parent / "workspace.json", optional=True)
        )
        try:
            transcript.stat()
        except OSError:
            raise _invalid("cannot stat the chat transcript") from None
        activity = entry.last_message_date * 1_000_000
        if activity < 0 or activity >= 2**63:
            raise _invalid("timestamp out of range")
        stamp = with_activity(fold_dependencies(base, tuple(dependencies)), activity)
        yield Located(
            source=stamp.source(connector_source_key(path, f"chat:{session_id}")),
            path=path,
            session=session_id,
            stamp=stamp,
            extra={"transcript": transcript},
        )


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
    serve(discover, enrich(read, "copilot"), read_batch=True, read_current=True)


# ---------------------------------------------------------------------------
# Workspace locations (native::location + platform URI paths)


# ---------------------------------------------------------------------------
# Typed snapshot model (chat/models.rs + chat/metadata.rs)


# A Reference is ("symbol", name, uri) | ("location", None, uri)
# | ("uri", None, uri) | ("other", None, None), mirroring the untagged
# enum's trial order: Symbol, Location, Uri, Other.


# ---------------------------------------------------------------------------
# Tool execution measurements (chat/metadata.rs)


# ---------------------------------------------------------------------------
# Normalisation (chat.rs normalize + the Reply passage machinery)


# ---------------------------------------------------------------------------
# Mutation-log replay (chat/replay.rs)


# ---------------------------------------------------------------------------
# Snapshot read (chat.rs snapshot)


def _parse(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    db = located.path
    session_id = located.session
    assert session_id is not None
    entries = _catalog(db)
    entry = entries.get(session_id) if entries is not None else None
    if entry is None or entry.is_external or entry.is_empty:
        raise _invalid("chat session is no longer in the catalog")
    transcript = _transcript(db, session_id)
    diagnostics = ReadDiagnostics()
    if transcript.suffix == ".jsonl":
        snapshot = _read_log(transcript, diagnostics)
        if snapshot is None:
            return None, diagnostics
    else:
        snapshot = _Snapshot(_read_json_file(transcript))
    if (
        snapshot.session_id != session_id
        or snapshot.version not in (None, 2, 3)
        or snapshot.creation_date < 0
    ):
        raise _invalid("unsupported snapshot version, session identity or timestamp")
    project = None
    working = (
        snapshot.working_directory
        if snapshot.working_directory is not None
        else entry.working_directory
    )
    if working is not None:
        project = _location(working)
    if project is None:
        project = _project(db)
    repository = snapshot.remote_url if snapshot.remote_url else None
    messages, summary_title, summary_updated = _normalize(session_id, snapshot.requests)
    title = (
        snapshot.custom_title
        if snapshot.custom_title is not None
        else snapshot.computed_title
    )
    if title is None or not title.strip():
        title = entry.title if entry.title.strip() else None
    if title is None:
        title = summary_title
    chat = Chat(
        id=stable_id("session", ["copilot-chat", session_id]),
        title=title,
        project=project,
        repository=repository,
        started_at=snapshot.creation_date,
        updated_at=max(entry.last_message_date, summary_updated or 0),
        messages=messages,
    )
    return chat, diagnostics


register(
    "copilot-chat",
    module="mash.connectors.copilot_chat",
    rust_provider="copilot",
)


if __name__ == "__main__":
    main()

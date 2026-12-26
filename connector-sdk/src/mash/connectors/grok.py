"""GROK reader: Cursor Agent, Cursor IDE and Grok Build session stores.

A faithful port of the Rust reader in `crates/mash-ingest/src/cursor.rs`
(the Agent blob store), `cursor/store.rs`, `cursor/models.rs`,
`cursor/proto.rs`, `cursor/text.rs`, `cursor/evidence.rs`, the IDE
composer reader in `cursor/ide.rs` with `cursor/ide/{store,models,
history,workspace}.rs`, and the Grok Build reader of the TG-008 delta in
`cursor/grok.rs` with `cursor/grok/{store,models}.rs`. One physical store
holds one of three layouts, selected by its schema exactly as the Rust
`Format` detection selects it: `meta`+`blobs` tables are a Cursor Agent
store; `ItemTable`+`cursorDiskKV` holding the agent host's session
manifest is a Grok Build store; the same table pair without a manifest
is a Cursor IDE store; an `ItemTable` alone is plain workspace state and
holds no sources.

Per James's naming decision (Dec 25, 2026) the family is GROK: the
Cursor layouts keep the Rust reader's `cursor` identity strings, and the
Grok Build layout uses `grok`, exactly as the TG-008 sources do.

Named approximations: a message role outside the SDK's five literals
(Rust `Role::Other`, e.g. an IDE bubble kind rendered as
`cursor-message-type-<n>`) fails the read, as the SDK cannot carry it;
canonical prose is charged at Rust ``String`` capacity (an explicit empty
file name is 8 B; substituting ``attachment`` is 32 B). Projections use
encoded lengths, which only moves the 32 MiB retained-replay limit.
"""

from __future__ import annotations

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
from mash.connectors import dialogue
from mash.connectors.common import (
    Dependency,
    FingerprintMemo,
    Located,
    discover_from,
    fold_dependencies,
    read_stable,
    stamp_session_store,
)
from mash.connectors.registry import register

from .enrichment import enrich
from .grok_agent import (
    _Accumulator,
    _entries,
    _first_user_title,
    _parse_agent,
)
from .grok_decode import (
    _decode_message,
)
from .grok_fields import (
    _file_uri_path,
    _HardError,
    _invalid,
    _is_int,
    _modified_ms,
    _parse_json,
    _unique,
)
from .grok_ide import (
    _IdeStore,
)
from .grok_ide_history import (
    _parse_ide,
)
from .grok_proto import (
    _ProtoRoot,
)
from .grok_store import (
    _AgentStore,
    _format,
    _GrokStore,
)

GROK = "grok"


# ---------------------------------------------------------------------------
# Strict JSON (records::decode) and typed field access


# ---------------------------------------------------------------------------
# Labels, platform paths, uniqueness (cursor.rs / platform.rs)


# ---------------------------------------------------------------------------
# Protobuf wire layer (prost decoding for the pinned cursor/proto.rs shapes)
#
# A parsed message is a list of (tag, wire, value) in wire order: an int
# for varint/fixed fields, bytes for length-delimited ones. Singular
# scalars take the last occurrence; oneof variants take the last
# occurrence across the whole variant set.


# ---------------------------------------------------------------------------
# The Vercel message model (cursor/models.rs)


# ---------------------------------------------------------------------------
# Display text (cursor/text.rs)


# ---------------------------------------------------------------------------
# Recorded turn evidence (cursor/evidence.rs)


# ---------------------------------------------------------------------------
# Stores and format detection (cursor.rs::format, cursor/store.rs,
# cursor/ide/store.rs, cursor/grok/store.rs)


# ---------------------------------------------------------------------------
# Message accumulation (cursor.rs::Messages, cursor/grok.rs::Messages)


# ---------------------------------------------------------------------------
# Cursor Agent layout (cursor.rs::parse_agent)


# ---------------------------------------------------------------------------
# Cursor IDE layout (cursor/ide.rs, cursor/ide/store.rs,
# cursor/ide/models.rs, cursor/ide/history.rs, cursor/ide/workspace.rs)


# ---------------------------------------------------------------------------
# Grok Build layout (cursor/grok.rs, cursor/grok/models.rs)


def _grok_meta(path: Path, session: str) -> dict[str, Any]:
    meta_path = path.with_name("meta.json")
    try:
        if meta_path.stat().st_size > 1024 * 1024:
            return {}
        record = _parse_json(meta_path.read_bytes())
    except (OSError, _HardError):
        return {}
    if not isinstance(record, dict):
        return {}
    session_id = record.get("sessionId")
    title = record.get("title")
    updated = record.get("updatedAtMs")
    workspaces = record.get("workspacePaths")
    if session_id is not None and not isinstance(session_id, str):
        return {}
    if title is not None and not isinstance(title, str):
        return {}
    if updated is not None and not _is_int(updated):
        return {}
    if workspaces is not None and (
        not isinstance(workspaces, list)
        or any(not isinstance(item, str) for item in workspaces)
    ):
        return {}
    if session_id is not None and session_id != session:
        return {}
    return {
        "title": title,
        "updated_at_ms": updated,
        "workspace_paths": workspaces,
    }


def _parse_grok(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    path = located.path
    store = _GrokStore(path)
    try:
        manifest = store.manifest()
        session = manifest["session_id"]
        if located.session != session:
            raise _invalid("Grok Build: source and native session identities disagree")
        hex_id = manifest["latest_root_blob_id_hex"]
        trimmed = hex_id.strip() if hex_id is not None else None
        if not trimmed:
            root = _ProtoRoot([])
        else:
            try:
                root_id = bytes.fromhex(trimmed)
            except ValueError:
                raise _invalid("Grok Build: invalid root identity") from None
            root = store.root(root_id)
        accumulator = _Accumulator(GROK, session)
        for message_id in root.messages:
            message = _decode_message(store.blob(message_id))
            accumulator.push_entries(
                message,
                _entries(message),
                hidden=message.is_summary,
                created_at=None,
            )
    finally:
        store.close()
    meta = _grok_meta(path, session)
    created_at = manifest["created_at_ms"]
    updated = meta.get("updated_at_ms")
    if updated is not None and updated < 0:
        updated = None
    if updated is None:
        updated = _modified_ms(path)
    updated_at = max(updated, created_at) if updated is not None else created_at
    project = _unique(
        file_path
        for uri in root.workspaces
        if (file_path := _file_uri_path(uri)) is not None
    )
    if project is None:
        project = _unique(
            item for item in (meta.get("workspace_paths") or []) if item.strip()
        )
    if project is None:
        project = accumulator.working_directory
    title = dialogue.title(meta["title"]) if meta.get("title") else None
    if title is None:
        title = _first_user_title(accumulator.items)
    chat = Chat(
        id=stable_id("session", [GROK, session]),
        title=title,
        project=project,
        repository=None,
        started_at=created_at,
        updated_at=updated_at,
        messages=accumulator.items,
    )
    return chat, ReadDiagnostics()


# ---------------------------------------------------------------------------
# Discovery (discovery.rs physical accept + per-layout session expansion)


def _accept(path: Path, explicit: bool) -> bool:
    if path.name in ("store.db", "state.vscdb", "session.sqlite"):
        return True
    return explicit and path.suffix.lower() in (".db", ".sqlite")


class _StoreFact:
    """One store's enumeration facts: its layout and session identities."""

    def __init__(
        self, layout: str, session: str | None, sessions: tuple[str, ...]
    ) -> None:
        self.layout = layout
        self.session = session
        self.sessions = sessions


_STORE_FACTS: FingerprintMemo[_StoreFact] = FingerprintMemo()


def _classify(item: Path) -> _StoreFact:
    layout = _format(item)
    if layout == "workspace":
        return _StoreFact(layout, None, ())
    if layout == "agent":
        store = _AgentStore(item)
        try:
            return _StoreFact(layout, store.metadata()["agent_id"], ())
        finally:
            store.close()
    if layout == "grok":
        store = _GrokStore(item)
        try:
            return _StoreFact(layout, store.manifest()["session_id"], ())
        finally:
            store.close()
    store = _IdeStore(item)
    try:
        return _StoreFact(layout, None, tuple(store.sessions()))
    finally:
        store.close()


def _enumerate(roots: tuple[Path, ...]) -> Iterator[Located | SourceProblem]:
    for item in walk_roots(roots, _accept):
        if isinstance(item, SourceProblem):
            yield item
            continue
        stamp = stamp_session_store(item)
        fact = _STORE_FACTS.get(item, stamp)
        if fact is None:
            fact = _classify(item)
            _STORE_FACTS.put(item, stamp, fact)
        if fact.layout == "workspace":
            continue
        if fact.layout == "agent":
            session = fact.session
            assert session is not None
            yield Located(
                source=stamp.source(connector_source_key(item, session)),
                path=item,
                session=session,
                stamp=stamp,
                extra={"format": "agent"},
            )
        elif fact.layout == "grok":
            session = fact.session
            assert session is not None
            folded = fold_dependencies(
                stamp,
                (Dependency(path=item.with_name("meta.json"), optional=True),),
            )
            yield Located(
                source=folded.source(connector_source_key(item, session)),
                path=item,
                session=session,
                stamp=folded,
                extra={"format": "grok"},
            )
        else:
            for found in fact.sessions:
                session = f"ide:{found}"
                yield Located(
                    source=stamp.source(connector_source_key(item, session)),
                    path=item,
                    session=session,
                    stamp=stamp,
                    extra={"format": "ide"},
                )


def discover(roots: tuple[Path, ...]) -> tuple[list[Source], bool]:
    return discover_from(_enumerate, roots)


def _parse(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    layout = located.extra.get("format")
    if layout == "agent":
        return _parse_agent(located)
    if layout == "grok":
        return _parse_grok(located)
    return _parse_ide(located)


def read(
    roots: tuple[Path, ...], source: Source
) -> tuple[Source, Chat | None, ReadDiagnostics]:
    return read_stable(_enumerate, _parse, roots, source)


def main() -> None:
    serve(discover, enrich(read, "cursor"), read_batch=True, read_current=True)


register(
    "grok",
    module="mash.connectors.grok",
    rust_provider="cursor",
)
register(
    "grok-build",
    module="mash.connectors.grok",
    rust_provider="grok",
)


if __name__ == "__main__":
    main()

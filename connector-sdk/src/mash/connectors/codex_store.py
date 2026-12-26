"""Codex paginated store reader: `thread_history_1.sqlite` threads.

A faithful port of the Rust reader in `crates/mash-ingest/src/
codex_store.rs` and `codex_store/items.rs`. Codex's app-server keeps
paginated thread history in `thread_history_1.sqlite` (items keyed by
thread, in rollout order) with thread metadata in the sibling
`state_5.sqlite`; only threads whose metadata records the `paginated`
history mode and that hold stored items become sources here — legacy
threads stay with the rollout reader, exactly as `codex_store::sources`
selects them. Item bodies are the app-server `ThreadItem` shapes: prose
items read as dialogue, tool items keep their canonical envelope as
context with the call recorded as activity, and realtime items read as
their transcript segments.

Named approximations: attachments are counted and charged at
``Source::retained_size`` (the message builder's spill accounting) but
not materialised — six exact 4 MiB data URLs are 16 bytes over the 32 MiB
connector frame once base64-encoded, so the export keeps Rust's `[Image]`
markers and leaves the bytes off the frame. The parity record does not
compare attachment lists. A realtime transcript role outside the SDK's five
literals (Rust `Role::Other`) fails the read; rollout (`.jsonl`) sources
under the same roots belong to the rollouts connector and are not
emitted here.
"""

from __future__ import annotations

from collections.abc import Iterator
from pathlib import Path
from typing import Literal

from mash.connector import (
    Chat,
    Execution,
    Message,
    ReadDiagnostics,
    Source,
    ToolCall,
    ToolCallActivity,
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
    Dependency,
    FingerprintMemo,
    Located,
    WireStamp,
    discover_from,
    fold_dependencies,
    read_stable,
    sqlite_read_only,
    stamp_session_store,
)
from mash.connectors.registry import register

from .codex_store_fields import (
    _content_token,
    _invalid,
    _Meta,
    _metadata,
    _parse_json,
    _req_dict,
    _req_str,
    _Stored,
    _stored,
)
from .codex_store_normalize import (
    _folder,
    _normalize_item,
    _normalize_realtime,
    _state_path,
)
from .enrichment import enrich

PROVIDER = "codex"
MAX_ITEM_BYTES = 64 * 1024 * 1024


# ---------------------------------------------------------------------------
# Strict JSON (records::decode, with the caller's byte limit)


# ---------------------------------------------------------------------------
# Canonical re-serialisation (serde's derived Serialize for the item bodies:
# struct fields in declaration order, nested Values in BTreeMap order)


# ---------------------------------------------------------------------------
# Thread metadata and stored-row accounting (codex_store.rs)


# ---------------------------------------------------------------------------
# Items (codex_store/items.rs)


# ---------------------------------------------------------------------------
# Discovery and parse (codex_store::sources / codex_store::parse)


def _accept(path: Path, explicit: bool) -> bool:
    return path.name == "thread_history_1.sqlite"


_STORE_FACTS: FingerprintMemo[tuple[list[tuple[str, _Stored]], dict[str, _Meta]]] = (
    FingerprintMemo()
)


def _enumerate(roots: tuple[Path, ...]) -> Iterator[Located | SourceProblem]:
    for item in walk_roots(roots, _accept):
        if isinstance(item, SourceProblem):
            yield item
            continue
        state_file = _state_path(item)
        base = stamp_session_store(item)
        folded = fold_dependencies(
            base,
            (
                Dependency(path=state_file),
                Dependency(path=Path(f"{state_file}-wal"), optional=True),
            ),
        )
        fact = _STORE_FACTS.get(item, folded)
        if fact is None:
            history = sqlite_read_only(item)
            try:
                state = sqlite_read_only(state_file)
                try:
                    threads = _stored(history, None)
                    metas = {tid: _metadata(state, tid) for tid, _ in threads}
                finally:
                    state.close()
            finally:
                history.close()
            fact = (threads, metas)
            _STORE_FACTS.put(item, folded, fact)
        threads, metas = fact
        for thread_id, stored in threads:
            if not thread_id:
                raise _invalid("empty thread identity")
            meta = metas[thread_id]
            if meta.mode != "paginated":
                continue
            activity = meta.updated * 1_000_000
            if meta.updated < 0 or activity >= 2**63:
                raise _invalid("thread timestamp is out of range")
            content = _content_token(stored, meta)
            stamp = WireStamp(
                size_bytes=folded.size_bytes,
                modified_ns=folded.modified_ns,
                fingerprint=folded.fingerprint,
                activity_ns=activity,
                content_bytes=content[0] if content else None,
                content_token=content[1] if content else None,
            )
            yield Located(
                source=stamp.source(connector_source_key(item, thread_id)),
                path=item,
                session=thread_id,
                stamp=stamp,
            )


def discover(roots: tuple[Path, ...]) -> tuple[list[Source], bool]:
    return discover_from(_enumerate, roots)


def _boundaries_execution(
    started: int | None, completed: int | None
) -> tuple[int | None, Literal["execution_boundaries"] | None]:
    start = started if started is not None and started >= 0 else None
    end = completed if completed is not None and completed >= 0 else None
    if start is not None and end is not None and end >= start:
        return end - start, "execution_boundaries"
    return None, None


def _merge_execution(
    call: ToolCallActivity, started: int | None, completed: int | None
) -> ToolCallActivity:
    """codex_store::parse's per-call execution merge with the row's times."""

    existing = call.execution
    duration = existing.duration_ms if existing is not None else None
    source = existing.duration_source if existing is not None else None
    if duration is None:
        duration, source = _boundaries_execution(started, completed)
    merged = Execution(
        status=existing.status if existing is not None else None,
        duration_ms=duration,
        started_at=started if started is not None and started >= 0 else None,
        completed_at=completed if completed is not None and completed >= 0 else None,
        duration_source=source,
    )
    if (
        merged.status is None
        and merged.duration_ms is None
        and merged.started_at is None
        and merged.completed_at is None
    ):
        merged = None  # type: ignore[assignment]
    return ToolCallActivity(
        name=call.name, call_id=call.call_id, input=call.input, execution=merged
    )


def _parse(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    path = located.path
    session = located.session
    if session is None:
        raise _invalid("missing thread identity")
    history = sqlite_read_only(path)
    try:
        state = sqlite_read_only(_state_path(path))
        try:
            meta = _metadata(state, session)
        finally:
            state.close()
        if meta.mode != "paginated" or meta.created < 0 or meta.updated < 0:
            raise _invalid("thread metadata changed or has invalid timestamps")
        has_times = history.execute(
            "SELECT count(*)=2 FROM pragma_table_info('thread_items') "
            "WHERE name IN ('started_at_ms','completed_at_ms')"
        ).fetchone()[0]
        times = (
            "started_at_ms,completed_at_ms"
            if has_times
            else "NULL AS started_at_ms,NULL AS completed_at_ms"
        )
        rows = history.execute(
            "SELECT turn_id,item_id,created_at_ms,item_json AS data,"
            "length(CAST(item_json AS BLOB)) AS bytes,0 AS realtime,"
            f"rollout_ordinal,{times} FROM thread_items WHERE thread_id=? "
            "UNION ALL SELECT '',item_id,created_at_ms,item_json,"
            "length(CAST(item_json AS BLOB)),1,rollout_ordinal,NULL,NULL "
            "FROM thread_realtime_items WHERE thread_id=? "
            "ORDER BY rollout_ordinal,item_id",
            (session, session),
        ).fetchall()
    finally:
        history.close()
    messages: list[Message | ToolCall | ToolResult] = []
    for (
        turn,
        item_id,
        created,
        data,
        byte_count,
        realtime,
        _ordinal,
        started,
        completed,
    ) in rows:
        if not item_id or type(created) is not int or created < 0:
            raise _invalid("item identity or timestamp is invalid")
        if type(byte_count) is not int or byte_count > MAX_ITEM_BYTES:
            raise _invalid("provider record exceeds the ingestion limit")
        if not isinstance(data, str):
            raise _invalid("item record is not text")
        record = _req_dict(_parse_json(data.encode(), MAX_ITEM_BYTES), "item")
        if realtime:
            if _req_str(record, "id", "realtime item") != item_id:
                raise _invalid("realtime item identity disagrees with its row")
            text = _normalize_realtime(record)
            domain = "realtime-message"
        else:
            if _req_str(record, "id", "item") != item_id:
                raise _invalid("item identity disagrees with its row")
            normalized = _normalize_item(record)
            if normalized is None:
                continue
            text = normalized
            domain = "message"
        call = text.call
        if call is not None:
            call = _merge_execution(call, started, completed)
        # ``text.attachment_retained`` is Rust's spill charge
        # (``Source::retained_size``). It stays off this frame: six exact
        # 4 MiB data URLs base64-encode to 16 bytes past the 32 MiB connector
        # frame, and Rust still emits the marker text after spilling.
        messages.append(
            Message(
                id=stable_id(domain, [PROVIDER, session, turn, item_id]),
                role=text.role,
                text=text.canonical,
                dialogue_text=dialogue.visible(text.role, text.dialogue),
                at=created,
                tool_calls=[call] if call is not None else [],
                tool_results=[text.result] if text.result is not None else [],
            )
        )
    chat = Chat(
        id=session,
        title=meta.title if meta.title else None,
        project=_folder(meta.cwd) if meta.cwd else None,
        repository=meta.repository,
        started_at=meta.created,
        updated_at=meta.updated,
        messages=messages,
        title_origin=(
            {"kind": "source-metadata", "field": "threads.title"}
            if meta.title
            else None
        ),
        timestamp_origins={
            "created_at": {
                "kind": "source-metadata",
                "field": "threads.created_at_ms"
                if meta.created_ms
                else "threads.created_at",
                "rule_version": 1,
            },
            "updated_at": {
                "kind": "source-metadata",
                "field": "threads.updated_at_ms"
                if meta.updated_ms
                else "threads.updated_at",
                "rule_version": 1,
            },
        },
    )
    return chat, ReadDiagnostics()


def read(
    roots: tuple[Path, ...], source: Source
) -> tuple[Source, Chat | None, ReadDiagnostics]:
    return read_stable(_enumerate, _parse, roots, source)


def main() -> None:
    serve(discover, enrich(read, "codex"), read_batch=True, read_current=True)


register(
    "codex-store",
    module="mash.connectors.codex_store",
    rust_provider="codex",
)


if __name__ == "__main__":
    main()

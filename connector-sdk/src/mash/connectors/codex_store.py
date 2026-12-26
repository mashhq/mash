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

Named approximations: attachments are counted against the Rust limit
but not materialised (the parity record does not compare attachment
lists, and the markers are part of the message content, as the Rust
reader renders them); a realtime transcript role outside the SDK's five
literals (Rust `Role::Other`) fails the read; rollout (`.jsonl`) sources
under the same roots belong to the rollouts connector and are not
emitted here.
"""

from __future__ import annotations

import json
import sqlite3
from collections.abc import Iterator
from pathlib import Path
from typing import Any, Literal, cast

from blake3 import blake3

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
    MAX_RECORD_BYTES,
    Dependency,
    Located,
    WireStamp,
    compact_json,
    discover_from,
    fold_dependencies,
    read_stable,
    sqlite_read_only,
    stamp_session_store,
)
from mash.connectors.registry import register

PROVIDER = "codex"
MAX_ITEM_BYTES = 64 * 1024 * 1024
MAX_FILES = 32
_ABSENT: Any = object()
_ROLES = {"user", "assistant", "system", "developer", "tool"}


class _HardError(Exception):
    """A parse failure the Rust reader reports as `failed/read_failed`."""


def _invalid(message: str) -> _HardError:
    return _HardError(f"Codex paginated history: {message}")


# ---------------------------------------------------------------------------
# Strict JSON (records::decode, with the caller's byte limit)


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


# ---------------------------------------------------------------------------
# Canonical re-serialisation (serde's derived Serialize for the item bodies:
# struct fields in declaration order, nested Values in BTreeMap order)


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


# ---------------------------------------------------------------------------
# Thread metadata and stored-row accounting (codex_store.rs)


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


def _folder(cwd: str) -> str:
    if cwd.startswith("\\\\?\\UNC\\"):
        return "\\\\" + cwd[len("\\\\?\\UNC\\") :]
    if cwd.startswith("\\\\?\\"):
        return cwd[len("\\\\?\\") :]
    return cwd


def _state_path(path: Path) -> Path:
    return path.with_name("state_5.sqlite")


# ---------------------------------------------------------------------------
# Items (codex_store/items.rs)

_TOOL_KINDS = {
    "commandExecution",
    "fileChange",
    "mcpToolCall",
    "dynamicToolCall",
    "collabAgentToolCall",
    "webSearch",
    "imageGeneration",
}


class _Text:
    def __init__(self, canonical: str, dialogue: str, role: Role) -> None:
        self.canonical = canonical
        self.dialogue = dialogue
        self.role = role
        self.attachments = 0
        self.call: ToolCallActivity | None = None
        self.result: ToolResultActivity | None = None


def _provider_execution(status: str | None, duration: int | None) -> Execution | None:
    duration_ms = duration if duration is not None and duration >= 0 else None
    if status is None and duration_ms is None:
        return None
    return Execution(
        status=status,
        duration_ms=duration_ms,
        duration_source="provider" if duration_ms is not None else None,
    )


class _ToolPayload:
    def __init__(self, record: dict[str, Any]) -> None:
        self.duration_ms = _opt_int(record, "durationMs", "tool item")
        self.status = _opt_str(record, "status", "tool item")
        self.tool = _opt_str(record, "tool", "tool item")
        self.name = _opt_str(record, "name", "tool item")
        self.arguments = record.get("arguments")
        # "id" is the Item's own field, captured before the flattened body
        # is decoded, so it never reaches the payload's context map.
        consumed = {"id", "type", "durationMs", "status", "tool", "name", "arguments"}
        self.context = {
            key: value for key, value in record.items() if key not in consumed
        }

    def tool_name(self, kind: str) -> str:
        if self.tool is not None:
            return self.tool
        if self.name is not None:
            return self.name
        return kind

    def execution(self) -> Execution | None:
        return _provider_execution(self.status, self.duration_ms)

    def canonical(self, kind: str) -> str:
        pairs: list[tuple[str, Any]] = [("type", kind)]
        if self.duration_ms is not None:
            pairs.append(("durationMs", self.duration_ms))
        if self.status is not None:
            pairs.append(("status", self.status))
        if self.tool is not None:
            pairs.append(("tool", self.tool))
        if self.name is not None:
            pairs.append(("name", self.name))
        if self.arguments is not None:
            pairs.append(("arguments", self.arguments))
        for key in sorted(self.context):
            pairs.append((key, self.context[key]))
        return _dump_struct(pairs)


def _input(record: Any) -> tuple[str, dict[str, Any]]:
    record = _req_dict(record, "user input")
    kind = record.get("type")
    if kind == "text":
        _req_str(record, "text", "text input")
    elif kind == "image":
        _opt_str(record, "url", "image input")
        _opt_str(record, "fileId", "image input")
    elif kind == "localImage":
        _req_str(record, "path", "localImage input")
    elif kind == "audio":
        _req_str(record, "url", "audio input")
    elif kind == "localAudio":
        _req_str(record, "path", "localAudio input")
    elif kind in ("skill", "mention"):
        _req_str(record, "name", f"{kind} input")
        _req_str(record, "path", f"{kind} input")
    else:
        raise _invalid("unknown user input type")
    return kind, record  # type: ignore[return-value]


def _user_text(text: _Text, content: Any) -> None:
    if not isinstance(content, list):
        raise _invalid("userMessage content is not a list")
    text.role = "user"
    canonical: list[str] = []
    dialogue: list[str] = []
    for raw in content:
        kind, record = _input(raw)
        if kind == "text":
            canonical.append(record["text"])
            dialogue.append(record["text"])
        elif kind == "image":
            if record.get("url") is None and record.get("fileId") is None:
                raise _invalid("image input has no URL or file identity")
            text.attachments += 1
            canonical.append("[Image]")
        elif kind == "localImage":
            text.attachments += 1
            canonical.append(f"[Image: {record['path']}]")
        elif kind == "audio":
            text.attachments += 1
            canonical.append("[Audio]")
        elif kind == "localAudio":
            text.attachments += 1
            canonical.append(f"[Audio: {record['path']}]")
        else:
            canonical.append(f"{record['name']}: {record['path']}")
    text.canonical = "\n".join(canonical)
    text.dialogue = "\n".join(dialogue)


def _normalize_item(record: dict[str, Any]) -> _Text | None:
    item_id = _req_str(record, "id", "item")
    kind = record.get("type")
    if not isinstance(kind, str):
        raise _invalid("item type is not a string")
    if kind in _TOOL_KINDS:
        payload = _ToolPayload(record)
        text = _Text(payload.canonical(kind), "", "assistant")
        text.call = ToolCallActivity(
            name=payload.tool_name(kind),
            call_id=item_id,
            input=payload.arguments,
            execution=payload.execution(),
        )
        return text
    if kind == "userMessage":
        content = record.get("content", _ABSENT)
        if content is _ABSENT:
            raise _invalid("userMessage has no content")
        text = _Text("", "", "assistant")
        _user_text(text, content)
    elif kind == "agentMessage":
        message = _req_str(record, "text", "agentMessage")
        if not message.strip():
            return None
        text = _Text(message, message, "assistant")
    elif kind == "hookPrompt":
        fragments = record.get("fragments", _ABSENT)
        if not isinstance(fragments, list):
            raise _invalid("hookPrompt fragments are not a list")
        texts = [
            _req_str(_req_dict(fragment, "hook fragment"), "text", "hook fragment")
            for fragment in fragments
        ]
        text = _Text("\n".join(texts), "", "developer")
    elif kind == "plan":
        text = _Text(
            _dump_struct(
                [("type", "plan"), ("text", _req_str(record, "text", "plan"))]
            ),
            "",
            "assistant",
        )
    elif kind == "reasoning":
        summary = _str_list(record, "summary", "reasoning")
        content = _str_list(record, "content", "reasoning")
        thinking = "\n".join(part for part in [*summary, *content] if part.strip())
        if not thinking:
            return None
        text = _Text(f"[Thinking] {thinking}", "", "assistant")
    elif kind == "functionCallOutput":
        payload = _ToolPayload(record)
        text = _Text(payload.canonical(kind), "", "tool")
        text.result = ToolResultActivity(call_id=item_id, execution=payload.execution())
    elif kind == "imageView":
        path = _req_str(record, "path", "imageView")
        text = _Text(
            _dump_struct([("type", "imageView"), ("path", path)]), "", "assistant"
        )
        text.attachments += 1
    elif kind == "sleep":
        duration = _req_int(record, "durationMs", "sleep")
        text = _Text(
            _dump_struct([("type", "sleep"), ("durationMs", duration)]),
            "",
            "assistant",
        )
    elif kind == "subAgentActivity":
        text = _Text(
            _dump_struct(
                [
                    ("type", "subAgentActivity"),
                    (
                        "agentThreadId",
                        _req_str(record, "agentThreadId", "subAgentActivity"),
                    ),
                    ("agentPath", _req_str(record, "agentPath", "subAgentActivity")),
                    ("kind", _req_str(record, "kind", "subAgentActivity")),
                ]
            ),
            "",
            "assistant",
        )
    elif kind in ("enteredReviewMode", "exitedReviewMode"):
        text = _Text(
            _dump_struct(
                [("type", kind), ("review", _req_str(record, "review", kind))]
            ),
            "",
            "assistant",
        )
    elif kind == "contextCompaction":
        text = _Text(_dump_struct([("type", "contextCompaction")]), "", "assistant")
    else:
        raise _invalid(f"unknown item type {kind!r}")
    if text.attachments > MAX_FILES:
        raise _invalid("too many item attachments")
    return text


def _presentation(value: Any) -> str:
    if value in ("WholeItem", "InlineMarkdown"):
        return json.dumps(value)
    record = _req_dict(value, "presentation")
    if set(record) == {"InlineVisualization"}:
        inner = _req_dict(record["InlineVisualization"], "presentation")
        index = _req_int(inner, "index", "presentation")
        return _dump_struct(
            [("InlineVisualization", _Raw(_dump_struct([("index", index)])))]
        )
    raise _invalid("unknown presentation")


def _normalize_realtime(record: dict[str, Any]) -> _Text:
    _req_str(record, "id", "realtime item")
    kind = record.get("type")
    if kind == "transcript_segment":
        _req_str(record, "realtime_session_id", "realtime item")
        role = _req_str(record, "role", "realtime item")
        if role not in _ROLES:
            raise _invalid("realtime role is outside the SDK roles")
        text = _req_str(record, "text", "realtime item")
        return _Text(text, text, cast("Role", role))
    if kind == "realtime_session_started":
        canonical = _dump_struct(
            [
                ("type", kind),
                (
                    "realtime_session_id",
                    _req_str(record, "realtime_session_id", "realtime item"),
                ),
            ]
        )
    elif kind == "realtime_session_closed":
        canonical = _dump_struct(
            [
                ("type", kind),
                (
                    "realtime_session_id",
                    _req_str(record, "realtime_session_id", "realtime item"),
                ),
                ("outcome", _req_str(record, "outcome", "realtime item")),
            ]
        )
    elif kind == "bem_item_promoted":
        canonical = _dump_struct(
            [
                ("type", kind),
                (
                    "realtime_session_id",
                    _req_str(record, "realtime_session_id", "realtime item"),
                ),
                ("turn_id", _req_str(record, "turn_id", "realtime item")),
                ("item_id", _req_str(record, "item_id", "realtime item")),
                (
                    "presentation",
                    _Raw(_presentation(record.get("presentation", _ABSENT))),
                ),
            ]
        )
    else:
        raise _invalid(f"unknown realtime item type {kind!r}")
    return _Text(canonical, "", "system")


# ---------------------------------------------------------------------------
# Discovery and parse (codex_store::sources / codex_store::parse)


def _accept(path: Path, explicit: bool) -> bool:
    return path.name == "thread_history_1.sqlite"


def _enumerate(roots: tuple[Path, ...]) -> Iterator[Located | SourceProblem]:
    for item in walk_roots(roots, _accept):
        if isinstance(item, SourceProblem):
            yield item
            continue
        state_file = _state_path(item)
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
        base = stamp_session_store(item)
        folded = fold_dependencies(
            base,
            (
                Dependency(path=state_file),
                Dependency(path=Path(f"{state_file}-wal"), optional=True),
            ),
        )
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
    )
    return chat, ReadDiagnostics()


def read(
    roots: tuple[Path, ...], source: Source
) -> tuple[Source, Chat | None, ReadDiagnostics]:
    return read_stable(_enumerate, _parse, roots, source)


def main() -> None:
    serve(discover, read, read_batch=True, read_current=True)


register(
    "codex-store",
    module="mash.connectors.codex_store",
    rust_provider="codex",
)


if __name__ == "__main__":
    main()

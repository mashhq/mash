"""Codex rollout reader: `rollout-*.jsonl` session histories.

A faithful port of the Rust reader in `crates/mash-ingest/src/parsers.rs`
(the `Fold` pass), `parsers/fold.rs`, `parsers/codex.rs` (the raw/completed
counterpart reconciliation), `json.rs` (the record model and content
projection) and `records/codex.rs` (the oversized lifecycle-line skip).
One file is one session; the session identity comes from its first
`session_meta`. Raw `response_item` records and completed `event_msg`
items describe the same dialogue twice, so the extractor reconciles
nearest counterparts by content digest and emits each utterance once.

One named approximation: a payload role outside the SDK's five
literals (Rust `Role::Other`) fails the read, as the SDK cannot carry
it. Attachments are materialised: a media block's or completed item's
retained source becomes an SDK attachment on the message (embedded
when the source carries the bytes, a metadata-only external reference
otherwise), alongside the `[Attachment: …]` markers in the message
content, exactly as the Rust reader renders them; the parity record
does not compare attachment lists.
"""

from __future__ import annotations

import json
import subprocess
from collections.abc import Iterator
from pathlib import Path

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
    MAX_RECORD_BYTES,
    Located,
    complete_json_lines,
    discover_from,
    read_stable,
    serde_json_error,
    stamp_plain_file,
)
from mash.connectors.registry import register

from .codex_content import (
    _ABSENT,
    _HardError,
    _RecordError,
)
from .codex_extract import (
    _Extractor,
    _Record,
)
from .enrichment import enrich

PROVIDER = "codex"


def _accept(path: Path, explicit: bool) -> bool:
    return path.suffix.lower() == ".jsonl"


def _enumerate(roots: tuple[Path, ...]) -> Iterator[Located | SourceProblem]:
    for item in walk_roots(roots, _accept):
        if isinstance(item, SourceProblem):
            yield item
            continue
        stamp = stamp_plain_file(item)
        yield Located(
            source=stamp.source(connector_source_key(item)),
            path=item,
            stamp=stamp,
        )


def discover(roots: tuple[Path, ...]) -> tuple[list[Source], bool]:
    return discover_from(_enumerate, roots)


def read(
    roots: tuple[Path, ...], source: Source
) -> tuple[Source, Chat | None, ReadDiagnostics]:
    return read_stable(_enumerate, _parse, roots, source)


def main() -> None:
    serve(discover, enrich(read, "codex"), read_batch=True, read_current=True)


# ---------------------------------------------------------------------------
# The record model (json.rs), decoded strictly where the Rust types are


# Content is ("text", str) | ("blocks", [_Block]) | ("block", _Block).


# ---------------------------------------------------------------------------
# Extraction (parsers/codex.rs)


# ---------------------------------------------------------------------------
# The fold pass (parsers/fold.rs) over the prefix capture


def _folder(path: str) -> str:
    if path.startswith("\\\\?\\UNC\\"):
        return "\\\\" + path[len("\\\\?\\UNC\\") :]
    if path.startswith("\\\\?\\"):
        return path[len("\\\\?\\") :]
    return path


_GIT_CACHE: dict[str, str | None] = {}


def _repository_origin(project: str) -> str | None:
    if project not in _GIT_CACHE:
        result: str | None = None
        if Path(project).is_absolute():
            try:
                output = subprocess.run(
                    ["git", "-C", project, "config", "--get", "remote.origin.url"],
                    capture_output=True,
                    timeout=10,
                    check=False,
                )
            except (OSError, subprocess.TimeoutExpired):
                output = None
            if output is not None and output.returncode == 0:
                url = output.stdout.decode("utf-8", errors="strict").strip()
                result = url or None
        _GIT_CACHE[project] = result
    return _GIT_CACHE[project]


def _skippable_event(raw: bytes) -> bool:
    """records::codex skip: an oversized lifecycle mirror, not dialogue."""

    try:
        envelope = json.loads(raw)
    except ValueError:
        return False
    if not isinstance(envelope, dict):
        return False
    payload = envelope.get("payload")
    if not isinstance(payload, dict):
        return False
    if envelope.get("type") == "event_msg":
        if payload.get("type") != "item_completed":
            return False
        item = payload.get("item")
        return isinstance(item, dict) and item.get("type") in (
            "FileChange",
            "CommandExecution",
        )
    if envelope.get("type") == "compacted":
        return (
            payload.get("replacement_history") is not None
            and payload.get("message") is not None
        )
    return False


def _parse(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    path = located.path
    diagnostics = ReadDiagnostics()
    rejected_count = 0
    readable_after = False
    extractor = _Extractor()
    session_id: str | None = None
    project: str | None = None
    repository: str | None = None
    messages: list[Message | ToolCall | ToolResult] = []
    summary_title: str | None = None
    summary_created: int | None = None
    summary_updated: int | None = None

    for number, line_bytes in complete_json_lines(path):
        if len(line_bytes) > MAX_RECORD_BYTES:
            if _skippable_event(line_bytes):
                continue
            raise _HardError("provider record exceeds the 8 MiB ingestion limit")
        try:
            line = line_bytes.decode("utf-8")
        except UnicodeDecodeError:
            if _skippable_event(line_bytes):
                continue
            raise _HardError("provider history contains invalid UTF-8") from None
        if not line.strip():
            continue
        try:
            value = json.loads(
                line,
                parse_constant=lambda constant: (_ for _ in ()).throw(
                    ValueError(constant)
                ),
            )
        except ValueError:
            value = _ABSENT
        if value is _ABSENT:
            failure = serde_json_error(line_bytes)
            column, category = failure if failure is not None else (1, "syntax")
            diagnostics.record(
                provider=PROVIDER,
                source=str(path),
                line=number,
                column=column,
                category=category,  # type: ignore[arg-type]
            )
            rejected_count += 1
            readable_after = False
            continue
        try:
            record = _Record(value)
        except _RecordError:
            diagnostics.record(
                provider=PROVIDER,
                source=str(path),
                line=number,
                column=len(line_bytes),
                category="data",
            )
            rejected_count += 1
            readable_after = False
            continue
        readable_after = rejected_count != 0
        # capture_metadata: the first non-empty cwd / repository wins.
        meta_cwd = (
            record.payload.cwd
            if record.kind == "session_meta" and record.payload
            else record.cwd
        )
        meta_repository = (
            record.payload.repository_url
            if record.kind == "session_meta" and record.payload
            else record.repository_url
        )
        if project is None and meta_cwd:
            project = _folder(meta_cwd)
        if repository is None and meta_repository:
            repository = meta_repository
        if session_id is None and record.kind == "session_meta":
            payload = record.payload
            if payload is not None:
                session_id = payload.id or payload.session_id
        extracted = extractor.next(record)
        if extracted is None:
            continue
        if not extracted.content.strip():
            continue
        projection = (
            extracted.dialogue_text
            if extracted.dialogue_text is not None
            else extracted.content
        )
        clean = dialogue.visible(extracted.role, projection)
        if clean != projection:
            extracted.dialogue_text = clean
        if session_id is None and extracted.session_id is not None:
            session_id = extracted.session_id
        ordinal = len(messages)
        key = extracted.source_id or str(ordinal)
        message = Message(
            id=stable_id("message", [PROVIDER, str(path), key]),
            role=extracted.role,
            text=extracted.content,
            dialogue_text=extracted.dialogue_text,
            at=extracted.created_at,
            model_requested=extracted.model_requested,
            tool_calls=extracted.tool_calls,
            tool_results=extracted.tool_results,
            attachments=extracted.attachments,
        )
        messages.append(message)
        if extracted.created_at is not None:
            summary_created = (
                extracted.created_at
                if summary_created is None
                else min(summary_created, extracted.created_at)
            )
            summary_updated = (
                extracted.created_at
                if summary_updated is None
                else max(summary_updated, extracted.created_at)
            )
        if summary_title is None and extracted.role == "user":
            summary_title = dialogue.title(projection)

    if (rejected_count and not readable_after) or not messages:
        return None, diagnostics
    chat_id = session_id or stable_id("session", [PROVIDER, str(path)])
    if repository is None and project is not None:
        repository = _repository_origin(project)
    chat = Chat(
        id=chat_id,
        title=summary_title,
        project=project,
        repository=repository,
        started_at=summary_created,
        updated_at=summary_updated,
        messages=messages,
    )
    return chat, diagnostics


register(
    "codex-rollouts",
    module="mash.connectors.codex",
    rust_provider="codex",
)


if __name__ == "__main__":
    main()

"""Claude Code reader: native JSONL transcripts under `projects/`.

A faithful port of the Rust reader in `crates/mash-ingest/src/parsers.rs`
(`claude_message`), `parsers/fold.rs` (the one-pass fold), `json.rs` (the
record, payload and content models and their projection), `json/origin.rs`
and `json/queued.rs` (who a user record belongs to, and queued prompts),
`parsers/claude.rs` (native UUID ancestry: the identity pass, parent
resolution and session transitions), `parsers/claude/replay.rs`
(compaction replay), and `claude.rs` (reconciliation of duplicate copies
and branch ordering). A transcript's messages are re-identified from
their native UUIDs (`claude-message` identities), re-parented onto the
nearest retained ancestor, and ordered parents-first with timestamp and
identity tie-breaks, exactly as the Rust reader orders them.

The one divergence this connector was commissioned to close — a tool
call whose input is an explicit JSON null versus no input at all — is
fixed in the SDK: `ToolCallActivity.input_present` now carries the
distinction the Rust `opaque` deserialiser preserves, and this reader
sets it from the block's field presence.

Attachments are materialised: a media block's retained source becomes
an SDK attachment on the message (embedded when the source carries the
bytes, a metadata-only external reference otherwise), alongside the
`[Attachment: …]` markers in the message content, as the Rust reader
renders them; the parity record does not compare attachment lists.
Named approximations: a payload role outside the SDK's five literals
(Rust `Role::Other`) fails the read; message origins are computed for
the projection rules that depend on them but not emitted, as the SDK
chat record carries no per-message origin beyond the person's.
"""

from __future__ import annotations

from collections.abc import Iterator
from pathlib import Path
from typing import Any, cast

from mash.connector import (
    JSON,
    Chat,
    Message,
    ReadDiagnostics,
    Role,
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
    Dependency,
    Located,
    discover_from,
    fold_dependencies,
    read_stable,
    serde_json_error,
    stamp_plain_file,
)
from mash.connectors.registry import register

from .claude_content import (
    _HardError,
    _Rejected,
    _Unprovable,
)
from .claude_identity import (
    _FoldMessage,
    _Identity,
)
from .claude_records import (
    _claude_message,
    _clean_projection,
    _decode_record,
    _folder,
    _Record,
    _repository_origin,
)
from .enrichment import enrich

PROVIDER = "claude-code"


# ---------------------------------------------------------------------------
# The record model (json.rs), decoded strictly where the Rust types are


# A decoded Content: ("text", str) | ("blocks", [_Block]) | ("block", _Block)


# ---------------------------------------------------------------------------
# Extracted messages (parsers.rs::claude_message)


# ---------------------------------------------------------------------------
# Native ancestry (parsers/claude.rs, parsers/claude/replay.rs)
#
# An ancestry value is ("missing",) | ("root",) | ("parent", uuid) |
# ("ambiguous",); a record's parent link is one of the first three.


# ---------------------------------------------------------------------------
# The fold (parsers/fold.rs)


class _Fold:
    def __init__(self, path: Path) -> None:
        self.path = path
        self.rejected_count = 0
        self.first_issue: dict[str, Any] | None = None
        self.readable_after = False
        self.messages: list[_FoldMessage] = []
        self.project: str | None = None
        self.repository: str | None = None
        self.named: str | None = None
        self.identity = _Identity()
        self.ended: _Unprovable | None = None

    def _diagnostics(self) -> ReadDiagnostics:
        return ReadDiagnostics(
            malformed_records=self.rejected_count,
            first_record_issue=self.first_issue,
        )

    def _capture_metadata(self, raw: _Record) -> None:
        source = raw.payload if raw.kind == "session_meta" and raw.payload else raw
        if self.project is None and source.cwd:
            self.project = _folder(source.cwd)
        if self.repository is None and source.repository_url:
            self.repository = source.repository_url

    def line(self, number: int, text: str, raw_line: bytes) -> None:
        if self.ended is not None or not text.strip():
            return
        try:
            raw = _decode_record(text)
        except _Rejected:
            self.rejected_count += 1
            if self.first_issue is None:
                issue = serde_json_error(raw_line)
                if issue is not None:
                    column, category = issue
                else:
                    column, category = len(raw_line), "data"
                self.first_issue = {
                    "provider": PROVIDER,
                    "source": str(self.path),
                    "line": number,
                    "column": column,
                    "category": category,
                }
            self.identity.interrupt()
            self.readable_after = False
            return
        self.readable_after = self.rejected_count != 0
        self._capture_metadata(raw)
        if raw.custom_title is not None:
            title = dialogue.title(raw.custom_title)
            if title is not None:
                self.named = title
        try:
            self.identity.observe(raw)
            extracted = _claude_message(raw)
            if extracted is None:
                return
            if not extracted.content.strip():
                return
            _clean_projection(extracted)
            self.identity.capture_session(extracted.session_id)
        except _Unprovable as error:
            self.ended = error
            return
        ordinal = len(self.messages)
        self.identity.keys.append(extracted.source_id)
        message_key = (
            extracted.source_id if extracted.source_id is not None else str(ordinal)
        )
        fold_id = stable_id("message", [PROVIDER, str(self.path), message_key])
        self.messages.append(_FoldMessage(extracted, fold_id))

    def read(self, data: bytes) -> None:
        position = 0
        number = 0
        while position < len(data):
            number += 1
            newline = data.find(b"\n", position)
            if newline == -1:
                chunk = data[position:]
                position = len(data)
            else:
                chunk = data[position:newline]
                position = newline + 1
            if chunk.endswith(b"\r"):
                chunk = chunk[:-1]
            if len(chunk) > MAX_RECORD_BYTES:
                raise _HardError("provider record exceeds the 8 MiB ingestion limit")
            try:
                text = chunk.decode("utf-8")
            except UnicodeDecodeError:
                raise _HardError("provider history contains invalid UTF-8") from None
            self.line(number, text, chunk)

    def finish(self) -> tuple[Chat | None, ReadDiagnostics]:
        if self.ended is not None:
            if self.rejected_count == 0:
                raise _HardError(str(self.ended))
            return None, self._diagnostics()
        if (self.rejected_count != 0 and not self.readable_after) or not self.messages:
            return None, self._diagnostics()
        fallback = stable_id("session", [PROVIDER, str(self.path)])
        thread = self.identity.thread_id(fallback)
        try:
            emitted = self.identity.normalize(thread, self.messages)
        except _Unprovable as error:
            if self.rejected_count == 0:
                raise _HardError(str(error)) from None
            return None, self._diagnostics()
        messages: list[Message | ToolCall | ToolResult] = []
        lineage: dict[str, JSON] = {}
        created_at: int | None = None
        updated_at: int | None = None
        title: str | None = None
        for message, context_parent in emitted:
            lineage[message.native_id] = context_parent
            if message.created_at is not None:
                created_at = (
                    message.created_at
                    if created_at is None
                    else min(created_at, message.created_at)
                )
                updated_at = (
                    message.created_at
                    if updated_at is None
                    else max(updated_at, message.created_at)
                )
            if title is None and message.role == "user":
                projection = (
                    message.dialogue_text
                    if message.dialogue_text is not None
                    else message.content
                )
                title = dialogue.title(projection)
            messages.append(
                Message(
                    id=message.native_id,
                    role=cast("Role", message.role),
                    text=message.content,
                    dialogue_text=message.dialogue_text,
                    at=message.created_at,
                    parent=context_parent if context_parent is not None else "",
                    model=message.model_observed,
                    tool_calls=message.calls,
                    tool_results=message.results,
                    attachments=message.attachments,
                )
            )
        repository = self.repository
        if repository is None and self.project is not None:
            repository = _repository_origin(self.project)
        chat = Chat(
            id=thread,
            title=self.named if self.named is not None else title,
            project=self.project,
            repository=repository,
            started_at=created_at,
            updated_at=updated_at,
            messages=messages,
            lineage=lineage,
        )
        return chat, self._diagnostics()


# ---------------------------------------------------------------------------
# Discovery and read


def _accept(path: Path, explicit: bool) -> bool:
    return path.suffix.lower() == ".jsonl"


def _meta_candidate(path: Path) -> Path | None:
    name = path.name
    if name.startswith("agent-") and name.endswith(".jsonl"):
        agent = name[len("agent-") : -len(".jsonl")]
        if agent:
            return path.with_name(f"agent-{agent}.meta.json")
    return None


def _enumerate(roots: tuple[Path, ...]) -> Iterator[Located | SourceProblem]:
    for item in walk_roots(roots, _accept):
        if isinstance(item, SourceProblem):
            yield item
            continue
        stamp = stamp_plain_file(item)
        candidate = _meta_candidate(item)
        if candidate is not None:
            stamp = fold_dependencies(
                stamp, (Dependency(path=candidate, optional=True),)
            )
        yield Located(
            source=stamp.source(connector_source_key(item)),
            path=item,
            stamp=stamp,
        )


def discover(roots: tuple[Path, ...]) -> tuple[list[Source], bool]:
    return discover_from(_enumerate, roots)


def _parse(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    try:
        data = located.path.read_bytes()
    except OSError as error:
        raise _HardError(str(error)) from None
    fold = _Fold(located.path)
    fold.read(data)
    return fold.finish()


def read(
    roots: tuple[Path, ...], source: Source
) -> tuple[Source, Chat | None, ReadDiagnostics]:
    return read_stable(_enumerate, _parse, roots, source)


def main() -> None:
    serve(discover, enrich(read, "claude-code"), read_batch=True, read_current=True)


register(
    "claude",
    module="mash.connectors.claude",
    rust_provider="claude-code",
)


if __name__ == "__main__":
    main()

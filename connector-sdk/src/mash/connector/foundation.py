"""Foundation helpers for built-in history connectors.

The custom-connector ``serve`` API intentionally stays small.  Built-in
connectors need a few additional framework properties before they can replace
the Rust readers safely:

* stable source identities and revision stamps;
* deterministic root discovery;
* isolation between physical stores and logical sources; and
* machine-readable inventories for parity checks.

This module provides those pieces without changing the wire protocol.  It
deliberately uses the same length-delimited BLAKE3 identity construction as
``SourceIdentity`` in the Rust ingest crate, followed by the same BLAKE3 hash
used for the connector-facing source key.  A Python connector can therefore be
introduced without inventing a second source namespace.
"""

from __future__ import annotations

import os
import stat
from collections.abc import Callable, Iterable, Iterator
from dataclasses import dataclass, field
from pathlib import Path
from typing import Literal

from blake3 import blake3

from .connector import ReadDiagnostics, Source
from .models import Chat
from .validation import InvalidChat

type ProblemStage = Literal[
    "configure",
    "discover",
    "enumerate",
    "read",
    "stamp",
    "validate",
]
type AcceptPath = Callable[[Path, bool], bool]
type EnumerateStore[T] = Callable[[Path], Iterable[T]]

MAX_PROBLEM_CHARS = 512

__all__ = [
    "ChatInventory",
    "Discovery",
    "FileStamp",
    "ReadDiagnostics",
    "SourceProblem",
    "connector_source_key",
    "inventory_chat",
    "isolate_stores",
    "require_complete",
    "source_identity_key",
    "stable_id",
    "stamp_file",
    "walk_roots",
]


def _delimited_hash(parts: Iterable[bytes]) -> str:
    digest = blake3()
    for part in parts:
        digest.update(len(part).to_bytes(8, "little"))
        digest.update(part)
    return digest.hexdigest()


def stable_id(domain: str, parts: Iterable[str]) -> str:
    """Return the Rust ``parsers::stable_id`` for a domain and its parts.

    BLAKE3 over the domain bytes, then each part preceded by a zero byte;
    the first 24 hex characters of the digest. Chat and message identities
    in every built-in reader are built with this helper, so the Python
    connectors compute the same identities instead of inventing their own.
    """

    digest = blake3()
    digest.update(domain.encode())
    for part in parts:
        digest.update(b"\x00")
        digest.update(part.encode())
    return digest.hexdigest()[:24]


def source_identity_key(path: Path, session: str | None = None) -> str:
    """Return the Rust ``SourceIdentity::key`` string for a file or session."""

    rendered = os.fspath(path)
    if session is None:
        return f"file:{rendered}"
    identity = _delimited_hash((rendered.encode(), session.encode()))
    return f"session:{identity}"


def connector_source_key(path: Path, session: str | None = None) -> str:
    """Return the connector-facing key derived from a source identity."""

    return blake3(source_identity_key(path, session).encode()).hexdigest()


@dataclass(frozen=True, kw_only=True)
class SourceProblem:
    """A non-fatal problem attached to one source, store, or scan stage."""

    stage: ProblemStage
    reason: str
    source_key: str | None = None
    error_type: str | None = None

    @classmethod
    def from_exception(
        cls,
        stage: ProblemStage,
        error: Exception,
        *,
        source_key: str | None = None,
    ) -> SourceProblem:
        # Exception text can contain a local path, but must never be allowed
        # to grow without bound in an inventory or progress record.  Connector
        # authors should put dialogue in a Chat, never in an exception.
        reason = " ".join(str(error).split())[:MAX_PROBLEM_CHARS]
        if not reason:
            reason = error.__class__.__name__
        return cls(
            stage=stage,
            reason=reason,
            source_key=source_key,
            error_type=error.__class__.__name__,
        )

    def as_dict(self) -> dict[str, str | None]:
        return {
            "stage": self.stage,
            "source_key": self.source_key,
            "error_type": self.error_type,
            "reason": self.reason,
        }


@dataclass(frozen=True, kw_only=True)
class FileStamp:
    """Size and modification stamp for a source and its dependencies."""

    size_bytes: int
    modified_ns: int
    activity_ns: int | None = None
    dependencies: tuple[Path, ...] = ()

    @property
    def revision(self) -> str:
        """A deterministic SDK revision for the observed file metadata."""

        parts = [
            str(self.size_bytes).encode(),
            str(self.modified_ns).encode(),
        ]
        for dependency in self.dependencies:
            parts.append(os.fspath(dependency).encode())
            try:
                metadata = dependency.stat()
            except OSError:
                parts.append(b"missing")
            else:
                parts.append(str(metadata.st_size).encode())
                parts.append(str(metadata.st_mtime_ns).encode())
        return _delimited_hash(parts)

    def source(
        self,
        path: Path,
        session: str | None = None,
    ) -> Source:
        return Source(
            key=connector_source_key(path, session),
            revision=self.revision,
            size_bytes=self.size_bytes,
            activity_ns=self.activity_ns or self.modified_ns,
        )


def stamp_file(
    path: Path,
    *,
    dependencies: Iterable[Path] = (),
    include_wal: bool = False,
) -> FileStamp:
    """Stamp a file, optionally including its SQLite WAL as a dependency.

    This mirrors the important Rust behaviour for session stores: a WAL that
    appears, disappears, or changes must change the observed source stamp.
    Dependency metadata is folded into the revision; required dependencies are
    also counted in the observed size when present.
    """

    deps = tuple(dependencies)
    if include_wal:
        wal = Path(f"{os.fspath(path)}-wal")
        if wal not in deps:
            deps = (*deps, wal)
    metadata = path.stat()
    size = metadata.st_size
    modified_ns = metadata.st_mtime_ns
    for dependency in deps:
        try:
            dep_metadata = dependency.stat()
        except FileNotFoundError:
            continue
        size += dep_metadata.st_size
        modified_ns = max(modified_ns, dep_metadata.st_mtime_ns)
    return FileStamp(
        size_bytes=size,
        modified_ns=modified_ns,
        activity_ns=modified_ns,
        dependencies=deps,
    )


@dataclass(kw_only=True)
class Discovery:
    """Sources and problems found under a set of configured roots."""

    sources: list[Source] = field(default_factory=list)
    problems: list[SourceProblem] = field(default_factory=list)
    complete: bool = True

    def as_dict(self) -> dict[str, object]:
        return {
            "complete": self.complete,
            "sources": [source.model_dump(mode="json") for source in self.sources],
            "problems": [problem.as_dict() for problem in self.problems],
        }


def walk_roots(
    roots: Iterable[Path],
    accept: AcceptPath,
) -> Iterator[Path | SourceProblem]:
    """Yield accepted files under roots, isolating per-root walk failures.

    ``accept(path, explicit)`` receives ``explicit=True`` only for a configured
    root itself and ``False`` for descendants.  Results are deterministic:
    roots are processed in the caller's order and directory entries are sorted.
    A missing or unreadable root yields one problem and does not prevent later
    roots from being scanned.
    """

    for root in roots:
        try:
            metadata = root.stat()
        except OSError as error:
            yield SourceProblem.from_exception("discover", error)
            continue
        if stat.S_ISREG(metadata.st_mode):
            if accept(root, True):
                yield root
            continue
        if not stat.S_ISDIR(metadata.st_mode):
            continue

        yield from _walk_directory(root, accept)


def _walk_directory(
    root: Path,
    accept: AcceptPath,
) -> Iterator[Path | SourceProblem]:
    pending_errors: list[OSError] = []

    def on_error(error: OSError) -> None:
        # os.walk reports errors through this callback rather than by raising.
        # Convert errors for this directory into problem markers in the stream.
        pending_errors.append(error)

    try:
        for directory, dirnames, filenames in os.walk(
            root,
            onerror=on_error,
            followlinks=False,
        ):
            dirnames.sort()
            for filename in sorted(filenames):
                candidate = Path(directory) / filename
                if accept(candidate, False):
                    yield candidate
            if pending_errors:
                yield SourceProblem.from_exception(
                    "discover",
                    pending_errors.pop(0),
                )
    except OSError as error:
        yield SourceProblem.from_exception("discover", error)


def isolate_stores[T](
    stores: Iterable[Path],
    enumerate_store: EnumerateStore[T],
) -> Iterator[T | SourceProblem]:
    """Enumerate logical sources store-by-store with failure isolation.

    A malformed physical store can lose its own sources; it must not lose the
    sources belonging to every other store.  This is the framework-level form
    of the TG-007 lesson.
    """

    for store in stores:
        try:
            yield from enumerate_store(store)
        except Exception as error:  # noqa: BLE001 - isolation is the API.
            yield SourceProblem.from_exception("enumerate", error)


@dataclass(frozen=True, kw_only=True)
class ChatInventory:
    """Counts used by the Rust/Python parity harness for one chat."""

    chat_id: str
    messages: int
    dialogue_messages: int
    dialogue_characters: int
    tool_records: int

    def as_dict(self) -> dict[str, int | str]:
        return {
            "chat_id": self.chat_id,
            "messages": self.messages,
            "dialogue_messages": self.dialogue_messages,
            "dialogue_characters": self.dialogue_characters,
            "tool_records": self.tool_records,
        }


def inventory_chat(chat: Chat) -> ChatInventory:
    """Count a materialised SDK chat in parity-harness terms."""

    messages = 0
    dialogue_messages = 0
    dialogue_characters = 0
    tool_records = 0
    for item in chat.messages:
        records = item.records()
        messages += len(records)
        for record in records:
            tools = record.get("tools")
            if isinstance(tools, dict) and (
                "tool_calls" in tools or "tool_results" in tools
            ):
                tool_records += 1
            dialogue = record.get("dialogue_text")
            content = record.get("content")
            # SDK Message.records leaves dialogue_text=None for canonical
            # dialogue; ToolCall/ToolResult force it to an empty string.
            if dialogue is None and isinstance(content, str) and content:
                dialogue_messages += 1
                dialogue_characters += len(content)
            elif isinstance(dialogue, str) and dialogue:
                dialogue_messages += 1
                dialogue_characters += len(dialogue)
    return ChatInventory(
        chat_id=chat.id,
        messages=messages,
        dialogue_messages=dialogue_messages,
        dialogue_characters=dialogue_characters,
        tool_records=tool_records,
    )


def require_complete(discovery: Discovery) -> Discovery:
    """Return a discovery, or raise if the caller required a complete scan."""

    if not discovery.complete:
        raise InvalidChat("source discovery was incomplete")
    return discovery

"""Chat provenance evidence for Python readers.

The host requires every read chat to carry ``enrichment`` evidence: for
each metadata field, where the value came from. The Rust connector
computes it in-process (``Evidence::capture`` in mash-ingest) before the
chat crosses the wire; this module is the SDK port of that capture, so a
Python reader emits the identical value. ``enrich`` wraps a reader's
read callback and attaches the evidence to each returned chat; the
serve loop then emits it with the chat.

Providers are named by their registry ``rust_provider`` strings. Only
the providers the Rust capture treats specially are named here; every
other provider gets the base unknown-origin evidence.
"""

from __future__ import annotations

from pathlib import Path

from mash.connector.chat import Chat
from mash.connector.connector import ReadChat, ReadResult, Source
from mash.connector.models import JSON

from . import dialogue

VERSION = 1

# Providers whose capture derives timestamp and title evidence from the
# messages themselves (Evidence::capture's summary branch).
_SUMMARY_PROVIDERS = {"claude-code", "codex"}
# Unconditional native field selections, as (title, project, repository)
# source fields (native_fields in the Rust capture).
_NATIVE_FIELDS: dict[str, tuple[str | None, str | None, str | None]] = {
    "claude-code": (None, "cwd", None),
    "codex": (None, "cwd", None),
    "opencode": ("session.title", "session.directory", "project.worktree"),
}
# Opencode timestamps are always selected from the session row.
_OPENCODE_TIMESTAMP_FIELDS = ("session.time_created", "session.time_updated")
# Codex adapter timestamp selections the selection validation accepts,
# per boundary (created, updated).
_CODEX_TIMESTAMP_FIELDS = (
    {"threads.created_at", "threads.created_at_ms"},
    {"threads.updated_at", "threads.updated_at_ms"},
)


class EvidenceError(ValueError):
    """The captured evidence contradicts the chat it describes."""


def _unknown() -> dict[str, JSON]:
    return {"kind": "unknown"}


def _as_origin(value: JSON | None) -> dict[str, JSON] | None:
    return value if isinstance(value, dict) else None


def _source_metadata(field: str) -> dict[str, JSON]:
    return {"kind": "source-metadata", "field": field}


def _summary(
    chat: Chat,
) -> tuple[int | None, str | None, int | None, str | None, str | None, str | None]:
    """Message-boundary summary, as ``Messages::summary`` in mash-ingest.

    Observes the rows the reader is about to emit, in emission order:
    the earliest and latest timestamps (ties keep the smallest message
    id) and the title of the first user message that yields one.
    """
    created_at: int | None = None
    created_id: str | None = None
    updated_at: int | None = None
    updated_id: str | None = None
    title: str | None = None
    title_id: str | None = None
    for item in chat.messages:
        for record in item.records():
            at = record.get("created_at")
            if isinstance(at, int):
                message_id = str(record["id"])
                if (
                    created_at is None
                    or at < created_at
                    or (
                        at == created_at
                        and (created_id is None or message_id < created_id)
                    )
                ):
                    created_id = message_id
                if (
                    updated_at is None
                    or at > updated_at
                    or (
                        at == updated_at
                        and (updated_id is None or message_id < updated_id)
                    )
                ):
                    updated_id = message_id
                created_at = at if created_at is None else min(created_at, at)
                updated_at = at if updated_at is None else max(updated_at, at)
            if title is None and record.get("role") == "user":
                dialogue_text = record.get("dialogue_text")
                projection = (
                    dialogue_text
                    if dialogue_text is not None
                    else str(record["content"])
                )
                found = dialogue.title(str(projection))
                if found is not None:
                    title = found
                    title_id = str(record["id"])
    return created_at, created_id, updated_at, updated_id, title, title_id


def _is_current_origin(origin: dict[str, JSON] | None) -> bool:
    if origin is None:
        return True
    if origin.get("kind") == "first-visible-user-message":
        message_id = origin.get("message_id")
        return (
            isinstance(message_id, str)
            and 1 <= len(message_id) <= 4096
            and origin.get("rule_version") == VERSION
        )
    return True


def _is_current_timestamp(origin: dict[str, JSON] | None) -> bool:
    if origin is None:
        return True
    kind = origin.get("kind")
    if kind == "source-metadata":
        return origin.get("rule_version") == VERSION
    if kind == "message-boundary":
        message_id = origin.get("message_id")
        return (
            isinstance(message_id, str)
            and 1 <= len(message_id) <= 4096
            and origin.get("rule_version") == VERSION
        )
    return True


def _timestamp_selection_current(
    provider: str,
    timestamps: dict[str, JSON],
    created_at: int | None,
    updated_at: int | None,
) -> bool:
    """Selection validation for adapter-supplied timestamp origins."""
    selected = (timestamps.get("created_at"), timestamps.get("updated_at"))
    if (selected[0] is None) != (created_at is None) or (selected[1] is None) != (
        updated_at is None
    ):
        return False
    for index, (raw_origin, boundary) in enumerate(
        zip(selected, ("minimum", "maximum"), strict=True)
    ):
        origin = _as_origin(raw_origin)
        if origin is None:
            if raw_origin is not None:
                return False
            continue
        kind = origin.get("kind")
        if provider == "codex":
            if kind == "message-boundary":
                if origin.get("selection") != boundary:
                    return False
            elif kind == "source-metadata":
                if origin.get("field") not in _CODEX_TIMESTAMP_FIELDS[index]:
                    return False
            else:
                return False
        elif provider == "claude-code":
            if kind != "message-boundary" or origin.get("selection") != boundary:
                return False
        elif provider == "opencode":
            if (
                kind != "source-metadata"
                or origin.get("field") != _OPENCODE_TIMESTAMP_FIELDS[index]
            ):
                return False
    return True


def capture(provider: str, chat: Chat) -> dict[str, JSON]:
    """Compute the wire ``enrichment`` value for one read chat.

    Mirrors ``Evidence::capture``: unknown origins for whatever metadata
    is present, summary-derived upgrades for the providers that select
    from their messages, native field selections, then any adapter
    origins the reader supplied (codex-store) in place of the defaults.
    Raises :class:`EvidenceError` when the result contradicts the chat,
    which fails the read exactly as the Rust capture error does.
    """
    title = chat.title
    project = chat.project
    repository = chat.repository
    created_at = chat.started_at
    updated_at = chat.updated_at
    evidence: dict[str, JSON] = {
        "version": VERSION,
        "title": _unknown() if title is not None else None,
        "project": _unknown() if project is not None else None,
        "repository": _unknown() if repository is not None else None,
        "timestamps": {
            "created_at": _unknown() if created_at is not None else None,
            "updated_at": _unknown() if updated_at is not None else None,
        },
    }
    timestamps = evidence["timestamps"]
    assert isinstance(timestamps, dict)
    if provider in _SUMMARY_PROVIDERS:
        s_created, s_created_id, s_updated, s_updated_id, s_title, s_title_id = (
            _summary(chat)
        )
        if created_at == s_created and s_created_id is not None:
            timestamps["created_at"] = {
                "kind": "message-boundary",
                "message_id": s_created_id,
                "selection": "minimum",
                "rule_version": VERSION,
            }
        if updated_at == s_updated and s_updated_id is not None:
            timestamps["updated_at"] = {
                "kind": "message-boundary",
                "message_id": s_updated_id,
                "selection": "maximum",
                "rule_version": VERSION,
            }
        if title is not None and title == s_title and s_title_id is not None:
            evidence["title"] = {
                "kind": "first-visible-user-message",
                "message_id": s_title_id,
                "rule_version": VERSION,
            }
    if provider == "opencode":
        for key, field in zip(
            ("created_at", "updated_at"), _OPENCODE_TIMESTAMP_FIELDS, strict=True
        ):
            if timestamps[key] is not None:
                timestamps[key] = {
                    "kind": "source-metadata",
                    "field": field,
                    "rule_version": VERSION,
                }
    native = _NATIVE_FIELDS.get(provider, (None, None, None))
    for key, field in zip(("title", "project", "repository"), native, strict=True):
        if evidence[key] is not None and field is not None:
            evidence[key] = _source_metadata(field)
    if chat.title_origin is not None:
        if title is None:
            raise EvidenceError("title origin has no selected title")
        evidence["title"] = chat.title_origin
    if chat.timestamp_origins is not None:
        if not _timestamp_selection_current(
            provider, chat.timestamp_origins, created_at, updated_at
        ):
            raise EvidenceError("timestamp origin does not match selected metadata")
        evidence["timestamps"] = chat.timestamp_origins
    _validate(evidence, title, project, repository, created_at, updated_at)
    return evidence


def _validate(
    evidence: dict[str, JSON],
    title: str | None,
    project: str | None,
    repository: str | None,
    created_at: int | None,
    updated_at: int | None,
) -> None:
    """The capture's closing check: evidence must match the metadata."""
    current = evidence.get("version") == VERSION
    timestamps = evidence.get("timestamps")
    if isinstance(timestamps, dict):
        current = current and all(
            _is_current_timestamp(_as_origin(timestamps.get(key)))
            for key in ("created_at", "updated_at")
        )
    current = current and all(
        _is_current_origin(_as_origin(evidence.get(key)))
        for key in ("title", "project", "repository")
    )
    matches = all(
        (evidence.get(key) is not None) == (value is not None)
        for key, value in (
            ("title", title),
            ("project", project),
            ("repository", repository),
        )
    )
    if isinstance(timestamps, dict):
        matches = (
            matches
            and (timestamps.get("created_at") is not None) == (created_at is not None)
            and (timestamps.get("updated_at") is not None) == (updated_at is not None)
        )
    if not (current and matches):
        raise EvidenceError("invalid adapter metadata evidence")


def enrich(read: ReadChat, provider: str) -> ReadChat:
    """Wrap a read callback so every returned chat carries evidence."""

    def wrapped(roots: tuple[Path, ...], source: Source) -> ReadResult:
        result = read(roots, source)
        chat = result[1]
        if chat is not None:
            chat.enrichment = capture(provider, chat)
        return result

    return wrapped


__all__ = ["VERSION", "EvidenceError", "capture", "enrich"]

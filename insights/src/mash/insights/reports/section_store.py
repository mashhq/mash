"""Written sections survive layout edits, but never a loss of their evidence."""

from __future__ import annotations

import hashlib
from pathlib import Path
from typing import Literal

import orjson
from filelock import FileLock
from pydantic import ValidationError

from ..errors import AnalyticsError
from ..models import ChatRef, Record
from ..reflection.history import PeriodHistory
from ..reflection.memory import MemoryRows, RecordRef
from ..reflection.models import Period, ReflectionContext
from ..reflection.writeup import still_cited
from .document_models import Builtin, Definition
from .reflections import SavedReflection
from .section_drafts import Draft, Provenance, as_writeup, checked, split
from .store import sync_directory, write_atomically

MAX_BYTES = 2 * 1024 * 1024
MAX_SECTIONS = 10_000


class SavedSection(Record):
    format_version: Literal[1] = 1
    scope_key: str
    provenance: Provenance
    content: Draft
    history_fingerprint: str
    chats: list[ChatRef]
    records: list[RecordRef]
    memory_fingerprint: str | None


class SectionResult(Record):
    state: Literal["current", "stale"]
    saved: SavedSection


class SectionStore:
    def __init__(self, reports_directory: Path):
        self.directory = reports_directory / "sections"
        self.directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.lock = FileLock(self.directory / ".lock", timeout=10, mode=0o600)

    def _path(self, definition: Definition, period: Period, kind: Builtin) -> Path:
        identity = [definition.scope_key(period), kind]
        name = hashlib.sha256(orjson.dumps(identity)).hexdigest()
        return self.directory / f"{name}.json"

    def adopt(self, definition: Definition, saved: SavedReflection) -> None:
        """Move paid text without changing its evidence or replacing newer sections.

        The caller holds the old store's lock and retires it only after every
        section is durable. An interrupted move resumes at the missing files.
        Reads still judge each section against current history and memory.
        """
        if saved.writeup.generated_by.via != "mashy":
            raise AnalyticsError("invalid_writeup", "Only Mashy's text can be moved.")
        provenance = Provenance(
            period=saved.period,
            source_revision=saved.source_revision,
            generated_by=saved.writeup.generated_by,
            generated_at=saved.writeup.generated_at,
        )
        with self.lock:
            for draft in split(saved.writeup):
                path = self._path(definition, saved.period, draft.kind)
                if path.exists() or path.is_symlink():
                    # Check the existing copy; never silently replace corruption.
                    held = read(path)
                    if held is not None:
                        if (
                            held.scope_key != definition.scope_key(saved.period)
                            or held.content.kind != draft.kind
                            or not held.provenance.period.same_as(saved.period)
                        ):
                            raise AnalyticsError(
                                "invalid_report", "The section identity does not match."
                            )
                        continue
                if sum(1 for _ in self.directory.glob("*.json")) >= MAX_SECTIONS:
                    raise AnalyticsError(
                        "report_limit", "Too many written sections are kept."
                    )
                section = SavedSection(
                    scope_key=definition.scope_key(saved.period),
                    provenance=provenance,
                    content=draft,
                    history_fingerprint=saved.history_fingerprint,
                    chats=saved.chats,
                    records=saved.records,
                    memory_fingerprint=saved.memory_fingerprint,
                )
                raw = orjson.dumps(section.model_dump(mode="json"))
                if len(raw) > MAX_BYTES:
                    raise AnalyticsError(
                        "report_limit", "This written section is too large."
                    )
                write_atomically(self.directory, path, raw)

    def save(
        self,
        definition: Definition,
        draft: Draft,
        provenance: Provenance,
        history: PeriodHistory,
        facts: ReflectionContext,
        memory: MemoryRows | None = None,
    ) -> SavedSection:
        content = checked(draft, provenance, history, facts)
        saved = SavedSection(
            scope_key=definition.scope_key(history.period),
            provenance=provenance,
            content=content,
            history_fingerprint=history.fingerprint(),
            chats=[
                ChatRef(source_id=source, chat_id=chat)
                for source, chat in sorted(history.chats)
            ],
            records=[]
            if memory is None
            else [
                RecordRef(source_id=source, record_id=record)
                for source, record in sorted(memory.names())
            ],
            memory_fingerprint=None if memory is None else memory.fingerprint(),
        )
        raw = orjson.dumps(saved.model_dump(mode="json"))
        if len(raw) > MAX_BYTES:
            raise AnalyticsError("report_limit", "This written section is too large.")
        path = self._path(definition, history.period, content.kind)
        with self.lock:
            if (
                not path.exists()
                and sum(1 for _ in self.directory.glob("*.json")) >= MAX_SECTIONS
            ):
                raise AnalyticsError(
                    "report_limit", "Too many written sections are kept."
                )
            write_atomically(self.directory, path, raw)
        return saved

    def get(
        self,
        definition: Definition,
        kind: Builtin,
        history: PeriodHistory,
        memory: MemoryRows | None = None,
    ) -> SectionResult | None:
        path = self._path(definition, history.period, kind)
        with self.lock:
            saved = read(path)
            if saved is None:
                return None
            if (
                saved.scope_key != definition.scope_key(history.period)
                or saved.content.kind != kind
                or not saved.provenance.period.same_as(history.period)
            ):
                raise AnalyticsError(
                    "invalid_report", "The section identity does not match."
                )
            lost = (
                not {(ref.source_id, ref.chat_id) for ref in saved.chats}
                <= history.chats.keys()
            )
            lost_memory = (
                memory is not None
                and not {(ref.source_id, ref.record_id) for ref in saved.records}
                <= memory.names()
            )
            if (
                lost
                or lost_memory
                or not still_cited(as_writeup(saved.content, saved.provenance), history)
            ):
                path.unlink()
                sync_directory(self.directory)
                return None
            current_memory = None if memory is None else memory.fingerprint()
            current = (
                saved.history_fingerprint == history.fingerprint()
                and saved.provenance.source_revision == history.dataset.source_revision
                and saved.memory_fingerprint == current_memory
            )
            return SectionResult(state="current" if current else "stale", saved=saved)


def read(path: Path) -> SavedSection | None:
    if path.is_symlink():
        raise AnalyticsError("invalid_report", "A saved section cannot be a link.")
    try:
        with path.open("rb") as handle:
            raw = handle.read(MAX_BYTES + 1)
    except FileNotFoundError:
        return None
    if len(raw) > MAX_BYTES:
        raise AnalyticsError(
            "invalid_report", "The saved section exceeds its size limit."
        )
    try:
        return SavedSection.model_validate_json(raw)
    except ValidationError as error:
        raise AnalyticsError(
            "invalid_report", "The saved section cannot be read."
        ) from error


def forget(directory: Path, chat_ids: set[str], record_ids: set[str]) -> int:
    """Visit every scope; unreadable copies are removed rather than retaining text."""
    directory = directory / "sections"
    if not directory.is_dir():
        return 0
    removed = 0
    with FileLock(directory / ".lock", timeout=10, mode=0o600):
        for path in directory.glob(".report-*"):
            path.unlink(missing_ok=True)
        for path in directory.glob("*.json"):
            try:
                saved = read(path)
                discard = saved is not None and (
                    any(ref.chat_id in chat_ids for ref in saved.chats)
                    or any(ref.record_id in record_ids for ref in saved.records)
                )
            except (AnalyticsError, OSError):
                discard = True
            if discard:
                path.unlink(missing_ok=True)
                removed += 1
        if removed:
            sync_directory(directory)
    return removed

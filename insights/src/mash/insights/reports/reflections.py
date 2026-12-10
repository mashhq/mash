"""Saved reflection writeups, and the facts they were read with.

A writeup is kept beside the group's saved reports, one file per machine
selection and period, and replaced when a new one is saved. It is served as
current while the period's history is unchanged and as stale once it grows or
changes. It keeps the period's chats: forgetting one of them deletes the
writeup at once (``forget``, which Mash asks for after the forget commits), and
a writeup that still names a forgotten chat or cited message, saved while the
forget ran or left by a runtime that was not reachable, is deleted when next
read, so nothing written from forgotten history lingers here.

Beside it, ``<key>.facts.json`` keeps the period's facts with the fingerprint
Mash's service computed for the period's history when they were measured, so a
period whose history is unchanged is served without reading it again. It is
replaced whenever the facts are measured again. Forgetting any chat deletes
every facts copy at once, since they are only a cache. A copy saved afterwards
from a read begun before the forget carries the old fingerprint, so its period
is measured again rather than served when next read.

A writeup saved in format 1, before areas, habits by project, friction and
automations, is not served: the period reads as written by no one, so the
page has Mashy write it again in the current format, and the new writeup
replaces the old file. Showing it as stale would show a page with half its
sections missing, and stale means the history changed, which it need not
have.
"""

from __future__ import annotations

import hashlib
from pathlib import Path
from typing import Literal

import orjson
from filelock import FileLock
from pydantic import ValidationError

from ..errors import AnalyticsError
from ..models import ChatRef, Record
from ..reflection.models import Period, ReflectionContext
from ..reflection.writeup_models import ReflectionWriteup, StaleReason
from .store import sync_directory, write_atomically

MAX_REFLECTION_BYTES = 2 * 1024 * 1024
MAX_REFLECTIONS = 1000
# A context carries at most 300 chats and a bounded sample (``context.py``).
MAX_FACTS_BYTES = 4 * 1024 * 1024
MAX_FACTS = 1000
FACTS_SUFFIX = ".facts.json"


# Saved writeups in this format are served; older ones read as none.
FORMAT = 2


class SavedReflection(Record):
    format_version: Literal[2] = 2
    nodes: list[str] | None
    period: Period
    history_fingerprint: str
    source_revision: str
    saved_at: str
    # The period's chats when saved; losing any of them invalidates the writeup.
    chats: list[ChatRef]
    writeup: ReflectionWriteup
    # The service's fingerprint of the period's history the writeup was last
    # found current against. Absent from writeups saved before it existed.
    month_fingerprint: str | None = None


class StaleWriteup(Record):
    """A writeup found stale, but not invalidated, against the facts beside it."""

    saved_at: str
    stale_reason: StaleReason
    # The writeup as served then, with the topic and area shares measured then.
    writeup: ReflectionWriteup


class SavedFacts(Record):
    format_version: Literal[2] = 2
    nodes: list[str] | None
    period: Period
    # The service's fingerprint of the period's history, and the facts code.
    fingerprint: str
    code: str
    saved_at: str
    context: ReflectionContext
    stale_writeup: StaleWriteup | None = None


def key(nodes: list[str] | None, period: Period) -> str:
    """One name per machine selection and period; the group is the directory."""
    identity = [sorted(nodes) if nodes is not None else None, list(period.identity())]
    return hashlib.sha256(orjson.dumps(identity)).hexdigest()


def older_format(raw: bytes) -> bool:
    """Whether a saved writeup predates this format: it is then not served."""
    try:
        version = orjson.loads(raw).get("format_version")
    except (orjson.JSONDecodeError, AttributeError):
        return False
    return isinstance(version, int) and version < FORMAT


class ReflectionStore:
    def __init__(self, reports_directory: str | Path):
        self.directory = Path(reports_directory) / "reflections"
        self.directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.lock = FileLock(self.directory / ".lock", timeout=10, mode=0o600)

    def _path(self, nodes: list[str] | None, period: Period) -> Path:
        return self.directory / f"{key(nodes, period)}.json"

    def _facts_path(self, nodes: list[str] | None, period: Period) -> Path:
        return self.directory / f"{key(nodes, period)}{FACTS_SUFFIX}"

    def _read(self, path: Path, limit: int) -> bytes | None:
        with self.lock:
            try:
                if path.is_symlink():
                    raise AnalyticsError(
                        "invalid_reflection", "A saved reflection cannot be a link."
                    )
                with path.open("rb") as handle:
                    raw = handle.read(limit + 1)
            except FileNotFoundError:
                return None
        if len(raw) > limit:
            raise AnalyticsError(
                "invalid_reflection", "The saved reflection exceeds the size limit."
            )
        return raw

    def get(self, nodes: list[str] | None, period: Period) -> SavedReflection | None:
        raw = self._read(self._path(nodes, period), MAX_REFLECTION_BYTES)
        if raw is None or older_format(raw):
            return None
        try:
            saved = SavedReflection.model_validate_json(raw)
        except ValidationError as error:
            raise AnalyticsError(
                "invalid_reflection", "The saved reflection format is unsupported."
            ) from error
        if not saved.period.same_as(period) or saved.nodes != nodes:
            raise AnalyticsError(
                "invalid_reflection", "The saved reflection identity does not match."
            )
        return saved

    def facts(self, nodes: list[str] | None, period: Period) -> SavedFacts | None:
        """The facts copy, or None when there is none or it cannot be used.

        The copy only spares a read: one this runtime cannot read, from another
        version or damaged, is measured again and replaced rather than failing.
        """
        try:
            raw = self._read(self._facts_path(nodes, period), MAX_FACTS_BYTES)
        except AnalyticsError:
            return None
        if raw is None:
            return None
        try:
            saved = SavedFacts.model_validate_json(raw)
        except ValidationError:
            return None
        if not saved.period.same_as(period) or saved.nodes != nodes:
            return None
        return saved

    def save_facts(self, saved: SavedFacts) -> None:
        """Keep the facts copy unless it is too large or the directory is full."""
        raw = orjson.dumps(saved.model_dump(mode="json"))
        if len(raw) > MAX_FACTS_BYTES:
            return
        path = self._facts_path(saved.nodes, saved.period)
        with self.lock:
            if (
                not path.exists()
                and sum(1 for _ in self.directory.glob(f"*{FACTS_SUFFIX}")) >= MAX_FACTS
            ):
                return
            write_atomically(self.directory, path, raw)

    def save(self, saved: SavedReflection) -> None:
        raw = orjson.dumps(saved.model_dump(mode="json"))
        if len(raw) > MAX_REFLECTION_BYTES:
            raise AnalyticsError(
                "reflection_limit", "The reflection exceeds the saved size limit."
            )
        path = self._path(saved.nodes, saved.period)
        with self.lock:
            if (
                not path.exists()
                and sum(
                    1
                    for name in self.directory.glob("*.json")
                    if not name.name.endswith(FACTS_SUFFIX)
                )
                >= MAX_REFLECTIONS
            ):
                raise AnalyticsError("reflection_limit", "Too many saved reflections.")
            write_atomically(self.directory, path, raw)

    def delete(self, nodes: list[str] | None, period: Period) -> None:
        with self.lock:
            self._path(nodes, period).unlink(missing_ok=True)
            sync_directory(self.directory)


def forget(reports_directory: str | Path, chat_ids: set[str]) -> int:
    """Delete every copy that may hold one of ``chat_ids``; return how many.

    A writeup goes when its saved chats name one of them, or when it cannot be
    read to tell. Facts copies (``*.facts.json``) all go: they only spare a
    read, and the next one measures them again. A directory that does not
    exist holds nothing and is not created.
    """
    directory = Path(reports_directory) / "reflections"
    if not directory.is_dir():
        return 0
    removed = 0
    with FileLock(directory / ".lock", timeout=10, mode=0o600):
        # A save writes its temporary file under this lock, so any left now
        # was left by an interrupted save and may hold the forgotten text.
        for leftover in directory.glob(".report-*"):
            leftover.unlink(missing_ok=True)
        for path in directory.glob("*.json"):
            if path.name.endswith(FACTS_SUFFIX) or _names(path, chat_ids):
                path.unlink(missing_ok=True)
                removed += 1
        if removed:
            sync_directory(directory)
    return removed


def _names(path: Path, chat_ids: set[str]) -> bool:
    """Whether the writeup at ``path`` names a chat, or cannot be read to tell."""
    try:
        if path.is_symlink():
            return True
        with path.open("rb") as handle:
            raw = handle.read(MAX_REFLECTION_BYTES + 1)
        saved = SavedReflection.model_validate_json(raw)
    except (OSError, ValidationError):
        return True
    return any(chat.chat_id in chat_ids for chat in saved.chats)

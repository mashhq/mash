"""Saved reflection writeups, and the facts they were read with.

A writeup is kept beside the group's saved reports, one file per machine
selection and period, and replaced when a new one is saved. It is served as
current while the period's history is unchanged and as stale once it grows or
changes. It keeps the period's chats: forgetting one of them deletes the
writeup at once (``forget``, which Mash asks for after the forget commits), and
a writeup that still names a forgotten chat or cited message, saved while the
forget ran or left by a runtime that was not reachable, is deleted when next
read, so nothing written from forgotten history lingers here. It keeps the
period's memory records the same way: forgetting one deletes the writeup, at
once or when next read.

Beside it, ``<key>.facts.json`` keeps the period's facts with the fingerprint
Mash's service computed for the period's history when they were measured, so a
period whose history is unchanged is served without reading it again. It is
replaced whenever the facts are measured again. Forgetting any chat or memory
record deletes every facts copy at once, since they are only a cache. A copy
saved afterwards from a read begun before the forget carries the old
fingerprint, so its period is measured again rather than served when next read.

``<key>.scores.json`` keeps the decision service's friction scores for the
period, each with a digest of what the service read to give it. Scoring a
month costs real money, so the scores do not live only in the facts copy,
which any read may replace: every read of the period counts friction from
them, a facts copy is served only while it was measured with the scores kept
now (its ``scores`` digest), and writing the period again sends the service
only the prompts with no score that still stands. Scores for prompts that
left the period or read differently are dropped when it is written again.
They name messages and hold numbers and digests, never text; forgetting a
chat removes its scores and keeps the rest.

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
from pydantic import Field, ValidationError

from ..errors import AnalyticsError
from ..models import ChatRef, Record
from ..reflection.memory import RecordRef
from ..reflection.models import Period, ReflectionContext
from ..reflection.writeup_models import Pushback, ReflectionWriteup, StaleReason
from .document_scope import Scope
from .store import sync_directory, write_atomically

MAX_REFLECTION_BYTES = 2 * 1024 * 1024
MAX_REFLECTIONS = 1000
# A context carries at most 300 chats and a bounded sample (``context.py``).
MAX_FACTS_BYTES = 4 * 1024 * 1024
MAX_FACTS = 1000
FACTS_SUFFIX = ".facts.json"
# At most 12,000 scores of a message reference and a number each.
MAX_SCORES_BYTES = 4 * 1024 * 1024
SCORES_SUFFIX = ".scores.json"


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
    # The period's memory records the writeup was written with, and their
    # fingerprint (``reflection/memory.py``): losing one invalidates the
    # writeup, and a change marks it stale. Absent from writeups saved before
    # memory was read.
    records: list[RecordRef] = Field(default_factory=list)
    memory_fingerprint: str | None = None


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
    # The digest of the kept scores the facts counted friction from; none
    # when no scores were kept for the period.
    scores: str | None = None


class SavedScores(Record):
    format_version: Literal[1] = 1
    nodes: list[str] | None
    period: Period
    saved_at: str
    pushback: Pushback


class KeptScores(Record):
    pushback: Pushback
    digest: str


def digest(raw: bytes) -> str:
    return hashlib.sha256(raw).hexdigest()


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
    def __init__(self, reports_directory: str | Path, scope: Scope | None = None):
        self.directory = Path(reports_directory) / "reflections"
        self.scope = scope
        self.directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.lock = FileLock(self.directory / ".lock", timeout=10, mode=0o600)

    def _path(self, nodes: list[str] | None, period: Period) -> Path:
        return self.directory / f"{self._key(nodes, period)}.json"

    def _facts_path(self, nodes: list[str] | None, period: Period) -> Path:
        return self.directory / f"{self._key(nodes, period)}{FACTS_SUFFIX}"

    def _scores_path(self, nodes: list[str] | None, period: Period) -> Path:
        return self.directory / f"{self._key(nodes, period)}{SCORES_SUFFIX}"

    def _key(self, nodes: list[str] | None, period: Period) -> str:
        base = key(nodes, period)
        # A report with just the machine selection is the existing monthly
        # selection. Keep its identity so paid scores and writeups are reused.
        if self.scope is None or self.scope == Scope(nodes=nodes):
            return base
        # Keep every scope in the same directory: forget visits all copies.
        return digest(
            orjson.dumps(
                [base, self.scope.model_dump(mode="json")],
                option=orjson.OPT_SORT_KEYS,
            )
        )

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

    def scores_digest(self, nodes: list[str] | None, period: Period) -> str | None:
        """The digest of the period's kept scores file, without reading it in."""
        raw = self._read(self._scores_path(nodes, period), MAX_SCORES_BYTES)
        return None if raw is None else digest(raw)

    def scores(self, nodes: list[str] | None, period: Period) -> KeptScores | None:
        """The period's kept scores; a damaged file fails rather than reading as none.

        Reading it as none would count the month without friction, silently.
        """
        raw = self._read(self._scores_path(nodes, period), MAX_SCORES_BYTES)
        if raw is None:
            return None
        try:
            saved = SavedScores.model_validate_json(raw)
        except ValidationError as error:
            raise AnalyticsError(
                "invalid_reflection", "The kept friction scores cannot be read."
            ) from error
        if not saved.period.same_as(period) or saved.nodes != nodes:
            raise AnalyticsError(
                "invalid_reflection",
                "The kept friction scores' identity does not match.",
            )
        return KeptScores(pushback=saved.pushback, digest=digest(raw))

    def save_scores(self, saved: SavedScores) -> str:
        """Keep the period's scores, replacing earlier ones; their digest."""
        raw = orjson.dumps(saved.model_dump(mode="json"))
        if len(raw) > MAX_SCORES_BYTES:
            raise AnalyticsError(
                "reflection_limit", "The friction scores exceed the saved size limit."
            )
        path = self._scores_path(saved.nodes, saved.period)
        with self.lock:
            if (
                not path.exists()
                and sum(1 for _ in self.directory.glob(f"*{SCORES_SUFFIX}"))
                >= MAX_REFLECTIONS
            ):
                raise AnalyticsError(
                    "reflection_limit", "Too many periods' friction scores are kept."
                )
            write_atomically(self.directory, path, raw)
        return digest(raw)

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
                    if not name.name.endswith((FACTS_SUFFIX, SCORES_SUFFIX))
                )
                >= MAX_REFLECTIONS
            ):
                raise AnalyticsError("reflection_limit", "Too many saved reflections.")
            write_atomically(self.directory, path, raw)

    def delete(self, nodes: list[str] | None, period: Period) -> None:
        with self.lock:
            self._path(nodes, period).unlink(missing_ok=True)
            self._facts_path(nodes, period).unlink(missing_ok=True)
            sync_directory(self.directory)


def forget(
    reports_directory: str | Path,
    chat_ids: set[str],
    record_ids: set[str] | None = None,
) -> int:
    """Delete every copy that may hold one of the chats or records; return how many.

    A writeup goes when its saved chats or memory records name one of them,
    or when it cannot be read to tell. Facts copies (``*.facts.json``) all go:
    they only spare a read, and the next one measures them again. Kept scores
    lose those chats' scores and keep the rest, which cost money to get; a
    scores file that cannot be read to tell goes. A directory that does not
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
        for path in directory.glob(f"*{SCORES_SUFFIX}"):
            removed += _forget_scores(directory, path, chat_ids)
        for path in directory.glob("*.json"):
            if path.name.endswith(SCORES_SUFFIX):
                continue
            if path.name.endswith(FACTS_SUFFIX) or _names(
                path, chat_ids, record_ids or set()
            ):
                path.unlink(missing_ok=True)
                removed += 1
        if removed:
            sync_directory(directory)
    return removed


def _names(path: Path, chat_ids: set[str], record_ids: set[str]) -> bool:
    """Whether the writeup at ``path`` names one of them, or cannot be read to tell."""
    try:
        if path.is_symlink():
            return True
        with path.open("rb") as handle:
            raw = handle.read(MAX_REFLECTION_BYTES + 1)
        saved = SavedReflection.model_validate_json(raw)
    except (OSError, ValidationError):
        return True
    return any(chat.chat_id in chat_ids for chat in saved.chats) or any(
        record.record_id in record_ids for record in saved.records
    )


def _forget_scores(directory: Path, path: Path, chat_ids: set[str]) -> int:
    """Drop the forgotten chats' scores from one kept file; 1 if it changed."""
    try:
        if path.is_symlink():
            raise ValueError
        with path.open("rb") as handle:
            raw = handle.read(MAX_SCORES_BYTES + 1)
        saved = SavedScores.model_validate_json(raw)
    except (OSError, ValueError):
        path.unlink(missing_ok=True)
        return 1
    kept = [
        score for score in saved.pushback.scores if score.ref.chat_id not in chat_ids
    ]
    if len(kept) == len(saved.pushback.scores):
        return 0
    pushback = saved.pushback.model_copy(update={"scores": kept})
    trimmed = saved.model_copy(update={"pushback": pushback})
    write_atomically(directory, path, orjson.dumps(trimmed.model_dump(mode="json")))
    return 1

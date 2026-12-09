"""Saved reflection writeups: the one copy of a reflection Mash keeps.

A writeup is kept beside the group's saved reports, one file per machine
selection and period, and replaced when a new one is saved. It is served as
current while the period's history is unchanged and as stale once it grows or
changes. It keeps the period's chats: when one of them, or a cited message, has
been forgotten, the writeup is deleted when next read, so nothing written from
forgotten history lingers here.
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
from ..reflection.models import Period, ReflectionWriteup
from .store import sync_directory, write_atomically

MAX_REFLECTION_BYTES = 2 * 1024 * 1024
MAX_REFLECTIONS = 1000


class SavedReflection(Record):
    format_version: Literal[1] = 1
    nodes: list[str] | None
    period: Period
    history_fingerprint: str
    source_revision: str
    saved_at: str
    # The period's chats when saved; losing any of them invalidates the writeup.
    chats: list[ChatRef]
    writeup: ReflectionWriteup


def key(nodes: list[str] | None, period: Period) -> str:
    """One name per machine selection and period; the group is the directory."""
    identity = [sorted(nodes) if nodes is not None else None, list(period.identity())]
    return hashlib.sha256(orjson.dumps(identity)).hexdigest()


class ReflectionStore:
    def __init__(self, reports_directory: str | Path):
        self.directory = Path(reports_directory) / "reflections"
        self.directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.lock = FileLock(self.directory / ".lock", timeout=10, mode=0o600)

    def _path(self, nodes: list[str] | None, period: Period) -> Path:
        return self.directory / f"{key(nodes, period)}.json"

    def get(self, nodes: list[str] | None, period: Period) -> SavedReflection | None:
        path = self._path(nodes, period)
        with self.lock:
            try:
                if path.is_symlink():
                    raise AnalyticsError(
                        "invalid_reflection", "A saved reflection cannot be a link."
                    )
                with path.open("rb") as handle:
                    raw = handle.read(MAX_REFLECTION_BYTES + 1)
            except FileNotFoundError:
                return None
        if len(raw) > MAX_REFLECTION_BYTES:
            raise AnalyticsError(
                "invalid_reflection", "The saved reflection exceeds the size limit."
            )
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
                and sum(1 for _ in self.directory.glob("*.json")) >= MAX_REFLECTIONS
            ):
                raise AnalyticsError("reflection_limit", "Too many saved reflections.")
            write_atomically(self.directory, path, raw)

    def delete(self, nodes: list[str] | None, period: Period) -> None:
        with self.lock:
            self._path(nodes, period).unlink(missing_ok=True)
            sync_directory(self.directory)

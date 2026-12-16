"""Saved questions: validated methods, never answers.

A saved question is the method that answers it (its plan's steps, checked
by the host) with the phrasings that name it. It holds no history, so a
forget has nothing to remove here: running the method again reads history
as it is then. Saving a method whose shape is already saved adds the
phrasing to that one instead of keeping a near-duplicate.
"""

from pathlib import Path

import orjson
from filelock import FileLock
from pydantic import ValidationError

from ..errors import AnalyticsError
from ..reports.store import sync_directory, write_atomically
from .models import (
    DeleteMethod,
    FindMethod,
    MethodsRequest,
    MethodsResult,
    SavedMethod,
    SaveMethod,
)

MAX_BYTES = 512 * 1024
MAX_METHODS = 500
MAX_PHRASINGS = 7


class MethodStore:
    def __init__(self, reports_directory: Path):
        self.directory = reports_directory / "questions"
        self.directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.lock = FileLock(self.directory / ".lock", timeout=10, mode=0o600)

    def path(self, identifier: str) -> Path:
        return self.directory / f"{identifier}.json"

    def all(self) -> list[SavedMethod]:
        found = []
        for path in sorted(self.directory.glob("*.json")):
            try:
                saved = read(path)
            except AnalyticsError:
                continue
            if saved is not None:
                found.append(saved)
        found.sort(key=lambda saved: saved.saved_at, reverse=True)
        return found

    def save(self, method: SavedMethod) -> SavedMethod:
        with self.lock:
            same = next(
                (held for held in self.all() if held.shape == method.shape), None
            )
            if same is not None:
                phrasings = list(same.phrasings)
                digests = list(same.phrasing_digests)
                for phrasing, digest in zip(
                    method.phrasings, method.phrasing_digests, strict=True
                ):
                    if digest not in digests and len(digests) < MAX_PHRASINGS:
                        phrasings.append(phrasing)
                        digests.append(digest)
                method = same.model_copy(
                    update={"phrasings": phrasings, "phrasing_digests": digests}
                )
            elif len(list(self.directory.glob("*.json"))) >= MAX_METHODS:
                raise AnalyticsError("report_limit", "Too many questions are saved.")
            raw = orjson.dumps(method.model_dump(mode="json"))
            if len(raw) > MAX_BYTES:
                raise AnalyticsError(
                    "report_limit", "This method is too large to save."
                )
            write_atomically(self.directory, self.path(method.id), raw)
        return method

    def delete(self, identifier: str) -> None:
        with self.lock:
            self.path(identifier).unlink(missing_ok=True)
            sync_directory(self.directory)

    def find(self, digest: str) -> list[SavedMethod]:
        with self.lock:
            return [held for held in self.all() if digest in held.phrasing_digests]


def execute(request: MethodsRequest, reports_dir: Path) -> MethodsResult:
    store = MethodStore(reports_dir)
    action = request.request
    if isinstance(action, SaveMethod):
        return MethodsResult(methods=[store.save(action.method)])
    if isinstance(action, DeleteMethod):
        store.delete(action.id)
        return MethodsResult(methods=[])
    if isinstance(action, FindMethod):
        return MethodsResult(methods=store.find(action.phrasing_digest))
    with store.lock:
        return MethodsResult(methods=store.all())


def read(path: Path) -> SavedMethod | None:
    if path.is_symlink():
        raise AnalyticsError("invalid_report", "A saved question cannot be a link.")
    try:
        with path.open("rb") as handle:
            raw = handle.read(MAX_BYTES + 1)
    except FileNotFoundError:
        return None
    if len(raw) > MAX_BYTES:
        raise AnalyticsError(
            "invalid_report", "A saved question exceeds its size limit."
        )
    try:
        return SavedMethod.model_validate_json(raw)
    except ValidationError as error:
        raise AnalyticsError(
            "invalid_report", "A saved question cannot be read."
        ) from error

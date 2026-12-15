"""Answers to a person's own report questions, kept until their evidence goes.

The host makes and checks each answer and decides whether it is current; this
store keeps it under the key the host names, finds answers to the same
question over the same scope, and removes every answer that cites a chat or
memory record when that is forgotten.
"""

from pathlib import Path

import orjson
from filelock import FileLock
from pydantic import ValidationError

from ..errors import AnalyticsError
from ..reports.store import sync_directory, write_atomically
from .models import AnswersRequest, AnswersResult, FindAnswers, GetAnswer, SavedAnswer

MAX_BYTES = 4 * 1024 * 1024
MAX_ANSWERS = 10_000


class AnswerStore:
    def __init__(self, reports_directory: Path):
        self.directory = reports_directory / "questions"
        self.directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.lock = FileLock(self.directory / ".lock", timeout=10, mode=0o600)

    def path(self, key: str) -> Path:
        return self.directory / f"{key}.json"

    def get(self, key: str) -> SavedAnswer | None:
        with self.lock:
            return read(self.path(key))

    def save(self, saved: SavedAnswer) -> SavedAnswer:
        raw = orjson.dumps(saved.model_dump(mode="json"))
        if len(raw) > MAX_BYTES:
            raise AnalyticsError("report_limit", "This answer is too large to keep.")
        path = self.path(saved.key)
        with self.lock:
            if (
                not path.exists()
                and sum(1 for _ in self.directory.glob("*.json")) >= MAX_ANSWERS
            ):
                raise AnalyticsError("report_limit", "Too many answers are kept.")
            write_atomically(self.directory, path, raw)
        return saved

    def find(self, question_digest: str, scope_digest: str) -> list[SavedAnswer]:
        found = []
        with self.lock:
            for path in sorted(self.directory.glob("*.json")):
                try:
                    saved = read(path)
                except AnalyticsError:
                    continue
                if (
                    saved is not None
                    and saved.question_digest == question_digest
                    and saved.scope_digest == scope_digest
                ):
                    found.append(saved)
        found.sort(key=lambda saved: saved.saved_at, reverse=True)
        return found[:5]


def execute(request: AnswersRequest, reports_dir: Path) -> AnswersResult:
    store = AnswerStore(reports_dir)
    action = request.request
    if isinstance(action, GetAnswer):
        saved = store.get(action.key)
        return AnswersResult(answers=[] if saved is None else [saved])
    if isinstance(action, FindAnswers):
        return AnswersResult(
            answers=store.find(action.question_digest, action.scope_digest)
        )
    return AnswersResult(answers=[store.save(action.saved)])


def read(path: Path) -> SavedAnswer | None:
    if path.is_symlink():
        raise AnalyticsError("invalid_report", "A kept answer cannot be a link.")
    try:
        with path.open("rb") as handle:
            raw = handle.read(MAX_BYTES + 1)
    except FileNotFoundError:
        return None
    if len(raw) > MAX_BYTES:
        raise AnalyticsError("invalid_report", "A kept answer exceeds its size limit.")
    try:
        return SavedAnswer.model_validate_json(raw)
    except ValidationError as error:
        raise AnalyticsError(
            "invalid_report", "A kept answer cannot be read."
        ) from error


def forget(directory: Path, chat_ids: set[str], record_ids: set[str]) -> int:
    """Remove every answer citing a forgotten chat or record, and unreadable ones."""
    directory = directory / "questions"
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

"""Saved wording, never execution plans or answers."""

from pathlib import Path

import orjson
from filelock import FileLock
from pydantic import ValidationError

from ..errors import AnalyticsError
from ..reports.store import sync_directory, write_atomically
from .models import (
    DeleteQuestion,
    QuestionsRequest,
    QuestionsResult,
    SavedQuestion,
    SaveQuestion,
)

MAX_BYTES = 512 * 1024
MAX_QUESTIONS = 500


def normalized(question: str) -> str:
    return " ".join(question.split()).lower().rstrip("?.! ")


class QuestionStore:
    def __init__(self, reports_directory: Path):
        self.directory = reports_directory / "questions"
        self.directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.lock = FileLock(self.directory / ".lock", timeout=10, mode=0o600)

    def path(self, identifier: str) -> Path:
        return self.directory / f"{identifier}.json"

    def all(self) -> list[SavedQuestion]:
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

    def save(self, question: SavedQuestion) -> SavedQuestion:
        with self.lock:
            words = {normalized(phrase) for phrase in question.phrasings}
            same = next(
                (
                    held
                    for held in self.all()
                    if words <= {normalized(phrase) for phrase in held.phrasings}
                ),
                None,
            )
            if same is not None:
                return same
            if self.path(question.id).exists():
                raise AnalyticsError(
                    "question_conflict", "This question ID is already saved."
                )
            if len(list(self.directory.glob("*.json"))) >= MAX_QUESTIONS:
                raise AnalyticsError("report_limit", "Too many questions are saved.")
            raw = orjson.dumps(question.model_dump(mode="json"))
            write_atomically(self.directory, self.path(question.id), raw)
        return question

    def delete(self, identifier: str) -> None:
        with self.lock:
            self.path(identifier).unlink(missing_ok=True)
            sync_directory(self.directory)


def execute(request: QuestionsRequest, reports_dir: Path) -> QuestionsResult:
    store = QuestionStore(reports_dir)
    action = request.request
    if isinstance(action, SaveQuestion):
        return QuestionsResult(questions=[store.save(action.question)])
    if isinstance(action, DeleteQuestion):
        store.delete(action.id)
        return QuestionsResult(questions=[])
    with store.lock:
        return QuestionsResult(questions=store.all())


def read(path: Path) -> SavedQuestion | None:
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
        saved = SavedQuestion.model_validate_json(raw)
        if saved.id != path.stem:
            raise AnalyticsError(
                "invalid_report", "The saved question ID does not match its file."
            )
        return saved
    except ValidationError as error:
        raise AnalyticsError(
            "invalid_report", "A saved question cannot be read."
        ) from error

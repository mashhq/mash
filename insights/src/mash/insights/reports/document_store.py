"""Revision-bound report definitions, separate from charts and generated text."""

import builtins
import re
from datetime import UTC, datetime
from pathlib import Path
from uuid import uuid4

import orjson
from filelock import FileLock
from pydantic import ValidationError

from ..errors import AnalyticsError
from .document_models import Definition, SavedDocument, require_question_periods
from .store import sync_directory, write_atomically

MAX_DOCUMENTS = 1000
MAX_DOCUMENT_BYTES = 4 * 1024 * 1024


class DocumentStore:
    def __init__(self, directory: Path):
        self.directory = directory / "documents"
        self.directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.lock = FileLock(self.directory / ".lock", timeout=10, mode=0o600)

    def list(self) -> builtins.list[SavedDocument]:
        with self.lock:
            paths = sorted(self.directory.glob("*.json"))
            if len(paths) > MAX_DOCUMENTS:
                raise AnalyticsError("report_limit", "Too many saved reports.")
            reports = [self._read(path.stem) for path in paths]
            return sorted(reports, key=lambda report: report.definition.name.casefold())

    def get(
        self, identifier: str, expected_revision: int | None = None
    ) -> SavedDocument:
        with self.lock:
            report = self._read(identifier)
            if expected_revision is not None:
                self._check_revision(report, expected_revision)
            return report

    def save(
        self,
        definition: Definition,
        *,
        identifier: str | None = None,
        expected_revision: int | None = None,
        question_periods: bool = True,
    ) -> SavedDocument:
        if (identifier is None) != (expected_revision is None):
            raise AnalyticsError(
                "report_revision", "Supply the report id and revision together."
            )
        with self.lock:
            require_question_periods(definition, question_periods)
            now = datetime.now(UTC).isoformat()
            if identifier is None:
                if sum(1 for _ in self.directory.glob("*.json")) >= MAX_DOCUMENTS:
                    raise AnalyticsError(
                        "report_limit", "Delete a report before saving another."
                    )
                report = SavedDocument(
                    id=uuid4().hex,
                    revision=1,
                    created_at=now,
                    updated_at=now,
                    definition=definition,
                )
            else:
                previous = self._read(identifier)
                self._check_revision(previous, expected_revision)
                require_question_periods(previous.definition, question_periods)
                report = previous.model_copy(
                    update={
                        "definition": definition,
                        "revision": previous.revision + 1,
                        "updated_at": now,
                    }
                )
            raw = orjson.dumps(report.model_dump(mode="json"))
            if len(raw) > MAX_DOCUMENT_BYTES:
                raise AnalyticsError(
                    "report_limit", "The report definition is too large."
                )
            write_atomically(self.directory, self._path(report.id), raw)
            return report

    def delete(self, identifier: str, expected_revision: int) -> None:
        with self.lock:
            self._check_revision(self._read(identifier), expected_revision)
            self._path(identifier).unlink()
            sync_directory(self.directory)

    def duplicate(
        self, identifier: str, expected_revision: int, name: str
    ) -> SavedDocument:
        with self.lock:
            previous = self._read(identifier)
            self._check_revision(previous, expected_revision)
            definition = Definition.model_validate(
                {
                    **previous.definition.model_dump(),
                    "name": name,
                }
            )
            return self.save(definition)

    @staticmethod
    def _check_revision(report: SavedDocument, expected: int | None) -> None:
        if report.revision != expected:
            raise AnalyticsError(
                "report_conflict", "This report changed. Reload it before editing."
            )

    def _path(self, identifier: str) -> Path:
        if re.fullmatch(r"[0-9a-f]{32}", identifier) is None:
            raise AnalyticsError("invalid_report_id", "Invalid report identifier.")
        return self.directory / f"{identifier}.json"

    def _read(self, identifier: str) -> SavedDocument:
        path = self._path(identifier)
        if path.is_symlink():
            raise AnalyticsError(
                "invalid_report", "A saved report cannot be a symbolic link."
            )
        try:
            with path.open("rb") as handle:
                raw = handle.read(MAX_DOCUMENT_BYTES + 1)
        except FileNotFoundError as error:
            raise AnalyticsError(
                "report_not_found", "This report no longer exists."
            ) from error
        if len(raw) > MAX_DOCUMENT_BYTES:
            raise AnalyticsError(
                "invalid_report", "The saved report exceeds the size limit."
            )
        try:
            report = SavedDocument.model_validate_json(raw)
        except ValidationError as error:
            raise AnalyticsError(
                "invalid_report", "The saved report format is unsupported."
            ) from error
        if report.id != identifier:
            raise AnalyticsError(
                "invalid_report", "The saved report identity does not match."
            )
        return report

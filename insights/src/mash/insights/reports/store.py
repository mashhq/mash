"""Private atomic report storage with revision checks across processes."""

import builtins
import os
import re
import tempfile
from datetime import UTC, datetime
from pathlib import Path
from uuid import uuid4

import orjson
from filelock import FileLock
from pydantic import ValidationError

from ..analysis.results import ClusterResult, TopicResult
from ..errors import AnalyticsError
from ..result import QueryResult
from .models import Definition, SavedReport

MAX_REPORT_BYTES = 20 * 1024 * 1024
MAX_REPORTS = 1000


class ReportStore:
    """Store report definitions in a directory chosen by the host.

    All operations lock the directory. Query execution happens outside this
    lock and returns its result only if the definition revision still matches.
    Results stay in memory, so forgotten excerpts never linger in report files.
    """

    def __init__(self, directory: str | Path):
        self.directory = Path(directory)
        self.directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.lock = FileLock(self.directory / ".lock", timeout=10, mode=0o600)

    def list(self) -> builtins.list[SavedReport]:
        with self.lock:
            paths = sorted(self.directory.glob("*.json"))
            if len(paths) > MAX_REPORTS:
                raise AnalyticsError("report_limit", "Too many saved reports.")
            reports = [self._read(path.stem) for path in paths]
            return sorted(reports, key=lambda report: report.definition.name.casefold())

    def get(self, report_id: str) -> SavedReport:
        with self.lock:
            return self._read(report_id)

    def save(
        self,
        definition: Definition,
        *,
        report_id: str | None = None,
        expected_revision: int | None = None,
    ) -> SavedReport:
        if (report_id is None) != (expected_revision is None):
            raise AnalyticsError(
                "report_revision", "Supply the report id and revision together."
            )
        with self.lock:
            now = datetime.now(UTC).isoformat()
            if report_id is None:
                if sum(1 for _ in self.directory.glob("*.json")) >= MAX_REPORTS:
                    raise AnalyticsError(
                        "report_limit", "Delete a report before saving another."
                    )
                report = SavedReport(
                    id=uuid4().hex,
                    revision=1,
                    created_at=now,
                    updated_at=now,
                    definition=definition,
                )
            else:
                report = self._read(report_id)
                self.check_revision(report, expected_revision)
                report = report.model_copy(
                    update={
                        "definition": definition,
                        "revision": report.revision + 1,
                        "updated_at": now,
                        "result": None,
                        "needs_refresh": True,
                    }
                )
            self._write(report)
            return report

    def complete_refresh(
        self,
        report_id: str,
        expected_revision: int,
        result: QueryResult | TopicResult | ClusterResult,
    ) -> SavedReport:
        with self.lock:
            report = self._read(report_id)
            self.check_revision(report, expected_revision)
            report = report.model_copy(
                update={
                    "result": result,
                    "needs_refresh": False,
                }
            )
            return report

    def delete(self, report_id: str, expected_revision: int) -> None:
        with self.lock:
            self.check_revision(self._read(report_id), expected_revision)
            self._path(report_id).unlink()
            self._sync_directory()

    def duplicate(
        self, report_id: str, expected_revision: int, name: str
    ) -> SavedReport:
        with self.lock:
            report = self._read(report_id)
            self.check_revision(report, expected_revision)
            definition = Definition.model_validate(
                {**report.definition.model_dump(), "name": name}
            )
            # FileLock is reentrant for this instance; creation uses the same quota.
            return self.save(definition)

    @staticmethod
    def check_revision(report: SavedReport, expected: int | None) -> None:
        if report.revision != expected:
            raise AnalyticsError(
                "report_conflict", "This report changed. Reload it before editing."
            )

    def _path(self, report_id: str) -> Path:
        if re.fullmatch(r"[0-9a-f]{32}", report_id) is None:
            raise AnalyticsError("invalid_report_id", "Invalid report identifier.")
        return self.directory / f"{report_id}.json"

    def _read(self, report_id: str) -> SavedReport:
        path = self._path(report_id)
        try:
            if path.is_symlink():
                raise AnalyticsError(
                    "invalid_report", "A saved report cannot be a symbolic link."
                )
            with path.open("rb") as handle:
                raw = handle.read(MAX_REPORT_BYTES + 1)
        except FileNotFoundError as error:
            raise AnalyticsError(
                "report_not_found", "This report no longer exists."
            ) from error
        if len(raw) > MAX_REPORT_BYTES:
            raise AnalyticsError(
                "invalid_report", "The saved report exceeds the size limit."
            )
        try:
            report = SavedReport.model_validate_json(raw)
        except ValidationError as error:
            raise AnalyticsError(
                "invalid_report", "The saved report format is unsupported."
            ) from error
        if report.id != report_id:
            raise AnalyticsError(
                "invalid_report", "The saved report identity does not match."
            )
        return report.model_copy(update={"result": None, "needs_refresh": True})

    def _write(self, report: SavedReport) -> None:
        raw = orjson.dumps(
            report.model_dump(mode="json", exclude={"result", "needs_refresh"})
        )
        if len(raw) > MAX_REPORT_BYTES:
            raise AnalyticsError(
                "report_limit", "The report exceeds the saved-result size limit."
            )
        write_atomically(self.directory, self._path(report.id), raw)

    def _sync_directory(self) -> None:
        sync_directory(self.directory)


def write_atomically(directory: Path, path: Path, raw: bytes) -> None:
    """Replace ``path`` with ``raw`` so a reader sees the old file or the new one."""
    descriptor, name = tempfile.mkstemp(prefix=".report-", dir=directory)
    temporary = Path(name)
    try:
        with os.fdopen(descriptor, "wb") as handle:
            handle.write(raw)
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(temporary, path)
        sync_directory(directory)
    finally:
        temporary.unlink(missing_ok=True)


def sync_directory(directory: Path) -> None:
    if os.name == "posix":
        descriptor = os.open(directory, os.O_RDONLY | os.O_DIRECTORY)
        try:
            os.fsync(descriptor)
        finally:
            os.close(descriptor)

"""Read the bounded report Mash left after scanning this exporter's files."""

import json
from dataclasses import dataclass
from pathlib import Path

from .models import InvalidChat


@dataclass(frozen=True)
class Problem:
    file: str
    reason: str


@dataclass(frozen=True)
class Status:
    """Last completed scan, not proof that newer source changes were indexed."""

    exporter: str
    checked_at: int
    files: int
    rejected: int
    problems: tuple[Problem, ...]
    omitted_problems: int


def read(path: Path, exporter: str) -> Status | None:
    try:
        with path.open("rb") as stream:
            data = stream.read(64 * 1024 + 1)
    except FileNotFoundError:
        return None
    if len(data) > 64 * 1024:
        raise InvalidChat("Mash's exporter report exceeds 64 KiB")
    try:
        value = json.loads(data)
    except (ValueError, UnicodeError) as error:
        raise InvalidChat("Mash's exporter report is not valid JSON") from error
    if not isinstance(value, dict) or value.get("exporter") != exporter:
        raise InvalidChat("Mash's exporter report has an invalid exporter")
    counts = []
    for field in ("checked_at", "files", "rejected", "omitted_problems"):
        count = value.get(field)
        if type(count) is not int or count < 0:
            raise InvalidChat(f"Mash's exporter report has an invalid {field}")
        counts.append(count)
    rows = value.get("problems")
    if not isinstance(rows, list) or len(rows) > 32:
        raise InvalidChat("Mash's exporter report has an invalid problems list")
    problems = []
    for row in rows:
        if not isinstance(row, dict):
            raise InvalidChat("Mash's exporter report has an invalid problem")
        file, reason = row.get("file"), row.get("reason")
        if (
            not isinstance(file, str)
            or not isinstance(reason, str)
            or len(file) > 256
            or len(reason) > 1024
        ):
            raise InvalidChat("Mash's exporter report has an invalid problem")
        problems.append(Problem(file=file, reason=reason))
    return Status(
        exporter=exporter,
        checked_at=counts[0],
        files=counts[1],
        rejected=counts[2],
        problems=tuple(problems),
        omitted_problems=counts[3],
    )

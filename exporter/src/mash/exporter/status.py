"""Read the bounded report Mash left after scanning this exporter's files."""

from dataclasses import dataclass
from pathlib import Path
from typing import Annotated, ClassVar

from pydantic import ConfigDict, Field, TypeAdapter, ValidationError

from .validation import InvalidChat, invalid

type Count = Annotated[int, Field(ge=0)]


@dataclass(frozen=True)
class Problem:
    file: Annotated[str, Field(max_length=256)]
    reason: Annotated[str, Field(max_length=1024)]


@dataclass(frozen=True)
class Status:
    """Last completed scan, not proof that newer source changes were indexed."""

    __pydantic_config__: ClassVar[ConfigDict] = ConfigDict(
        strict=True, hide_input_in_errors=True
    )

    exporter: str
    checked_at: Count
    files: Count
    rejected: Count
    problems: Annotated[tuple[Problem, ...], Field(max_length=32)]
    omitted_problems: Count


STATUS = TypeAdapter(Status)


def read(path: Path, exporter: str) -> Status | None:
    try:
        with path.open("rb") as stream:
            data = stream.read(64 * 1024 + 1)
    except FileNotFoundError:
        return None
    if len(data) > 64 * 1024:
        raise InvalidChat("Mash's exporter report exceeds 64 KiB")
    try:
        status = STATUS.validate_json(data, strict=True)
    except ValidationError as error:
        raise InvalidChat(
            f"Mash's exporter report is invalid: {invalid(error)}"
        ) from error
    if status.exporter != exporter:
        raise InvalidChat("Mash's exporter report has an invalid exporter")
    return status

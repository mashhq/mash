"""Read a simple agent's CSV history over the connector pipe.

CSV columns: id,role,text,at (Unix milliseconds; at may be empty).
Configure each CSV file as a root. The file stem is the stable chat ID.
"""

import csv
from collections.abc import Iterator
from pathlib import Path
from typing import cast

from mash import exporter
from mash.exporter.models import Role


def messages(path: Path) -> Iterator[exporter.Message]:
    with path.open(encoding="utf-8", newline="") as stream:
        rows = csv.DictReader(stream)
        if rows.fieldnames != ["id", "role", "text", "at"]:
            raise exporter.InvalidChat("CSV columns must be id,role,text,at")
        for row in rows:
            yield exporter.Message(
                id=row["id"],
                role=cast(Role, row["role"]),
                text=row["text"],
                at=int(row["at"]) if row["at"] else None,
            )


def source(path: Path) -> exporter.Source:
    stat = path.stat()
    return exporter.Source(
        key=path.stem,
        revision=f"{stat.st_size}:{stat.st_mtime_ns}:{stat.st_ctime_ns}",
        size_bytes=stat.st_size,
        activity_ns=stat.st_mtime_ns,
    )


def discover(roots: tuple[Path, ...]) -> tuple[list[exporter.Source], bool]:
    sources = [source(path) for path in roots]
    if len({item.key for item in sources}) != len(sources):
        raise exporter.InvalidChat("each CSV must have a distinct file stem")
    return sources, True


def read(
    roots: tuple[Path, ...], offered: exporter.Source
) -> tuple[exporter.Source, exporter.Chat | None]:
    path = next((path for path in roots if path.stem == offered.key), None)
    if path is None:
        raise exporter.InvalidChat("unknown CSV history")
    before = source(path)
    if before != offered:
        return before, None
    try:
        chat = exporter.Chat(
            id=offered.key, title="Reference agent", messages=list(messages(path))
        )
    except (ValueError, csv.Error) as error:
        raise exporter.InvalidChat("invalid CSV history") from error
    after = source(path)
    if after != before:
        return after, None
    return after, chat


if __name__ == "__main__":
    exporter.serve(discover, read)

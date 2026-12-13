"""Export a simple agent's CSV history through the SDK.

CSV columns: id,role,text,at (Unix milliseconds; at may be empty).
The source must preserve IDs. --append is only for append-only sources;
the default snapshot mode also carries corrections to earlier messages.
"""

# The example, like the SDK, intentionally requires only the standard library.
import argparse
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


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("history", type=Path)
    parser.add_argument("--session", required=True, help="stable source session ID")
    parser.add_argument("--append", action="store_true")
    parser.add_argument("--inbox", type=Path, help="override ~/.mash/inbox")
    args = parser.parse_args()
    inbox = exporter.Inbox("reference", root=args.inbox)
    chat = exporter.Chat(id=args.session, title="Reference agent")
    if args.append:
        with inbox.append(chat.id, chat) as log:
            for message in messages(args.history):
                if not log.contains(message.id):
                    log.add(message)
    else:
        for message in messages(args.history):
            chat.add(message)
        inbox.write(chat, complete=True)


if __name__ == "__main__":
    main()

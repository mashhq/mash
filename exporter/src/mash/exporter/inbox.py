"""Atomic snapshots in an exporter's own local inbox directory."""

import re
from collections.abc import Generator
from contextlib import contextmanager
from hashlib import sha256
from pathlib import Path
from typing import TYPE_CHECKING

from . import files
from .codec import Sequence, encode
from .models import JSON, Chat
from .status import Status, read
from .validation import MAX_BYTES, InvalidChat


class Inbox:
    """Write agent chats under ``~/.mash/inbox/<name>`` by default.

    The SDK writes files only. Mash must have custom histories enabled and
    index them explicitly or through an opted-in ``index --watch`` process.
    """

    def __init__(self, name: str, *, root: Path | None = None) -> None:
        if (
            not isinstance(name, str)
            or re.fullmatch(r"[a-z0-9][a-z0-9_-]{0,63}", name) is None
        ):
            raise InvalidChat(
                "exporter name needs 1–64 lowercase letters, digits, '-' or '_'"
            )
        self.name = name
        self.directory = (
            Path.home() / ".mash" / "inbox" if root is None else root
        ) / name
        if self.directory.is_symlink():
            raise InvalidChat("an exporter directory cannot be a symbolic link")
        self.directory.mkdir(mode=0o700, parents=True, exist_ok=True)

    def _paths(self, chat: Chat) -> tuple[Path, Path, Path]:
        chat.metadata()
        # Source IDs are data, never paths, even when they contain separators.
        name = sha256(chat.id.encode()).hexdigest()
        return (
            self.directory / f"{name}.json",
            self.directory / f"{name}.jsonl",
            self.directory / f"{name}.lock",
        )

    def status(self, *, reports: Path | None = None) -> Status | None:
        """Read Mash's last local scan report; None means no report exists.

        ``reports`` overrides the configuration directory's
        ``ingestion/inbox-reports`` when an inbox has a custom location.
        This method never contacts Mash or starts indexing.
        """
        directory = reports or self.directory.parent.parent / "ingestion/inbox-reports"
        return read(directory / f"{self.name}.json", self.name)

    def _header(
        self, chat: Chat, complete: bool, *, version: int = 1
    ) -> dict[str, JSON]:
        if type(complete) is not bool:
            raise InvalidChat("complete must state whether this is all known history")
        return {
            "version": version,
            "exporter": self.name,
            "chat": chat.metadata(),
            "coverage": "complete" if complete else "incomplete",
        }

    def write(self, chat: Chat, *, complete: bool) -> Path:
        """Atomically replace a chat, preserving an existing log's filename.

        Incomplete exports remain diagnosable files; Mash keeps the previous
        successfully indexed chat until a complete export becomes available.
        """
        snapshot, log, lock = self._paths(chat)
        sequence = Sequence()
        messages: list[JSON] = []
        for message in chat.messages:
            records = sequence.prepare(message.records())
            sequence.accept(records)
            messages.extend(records)
        version = (
            2
            if chat.origin is not None
            or any(isinstance(row, dict) and "source" in row for row in messages)
            else 1
        )
        header = self._header(chat, complete, version=version)
        with files.lock(lock):
            if snapshot.exists() and log.exists():
                raise InvalidChat("both snapshot and log exist for this chat")
            if log.exists():
                data = encode({"kind": "header", **header}) + b"\n"
                data += b"".join(
                    encode({"kind": "message", "message": message}) + b"\n"
                    for message in messages
                )
                data += encode({"kind": "commit", "messages": len(messages)}) + b"\n"
                path = log
            else:
                data = encode({"header": header, "messages": messages}) + b"\n"
                path = snapshot
            if len(data) > MAX_BYTES:
                raise InvalidChat("inbox file exceeds 256 MiB")
            files.replace(path, data)
        return path

    @contextmanager
    def append(
        self, identity: str, chat_info: Chat, *, provenance: bool = False
    ) -> Generator["Log"]:
        """Open an append log; reopening keeps IDs and discards an unfinished tail.

        Start a growing chat in this mode. A snapshot cannot be appended to;
        replace it with ``write``. Use ``write`` to correct a log or its metadata.
        """
        from .log import Log

        if type(provenance) is not bool:
            raise InvalidChat("provenance must be a boolean")
        if identity != chat_info.id or chat_info.messages:
            raise InvalidChat("append needs matching chat metadata without messages")
        snapshot, path, lock = self._paths(chat_info)
        with files.lock(lock):
            if snapshot.exists():
                raise InvalidChat("chat uses snapshots; update it with inbox.write")
            version = 2 if provenance or chat_info.origin is not None else 1
            with Log(path, self._header(chat_info, True, version=version)) as log:
                yield log


# Only needed by annotations: importing it at runtime would create a cycle.
if TYPE_CHECKING:
    from .log import Log

"""Append-only histories with a complete-prefix marker after each addition."""

import json
import os
from pathlib import Path
from types import TracebackType
from typing import BinaryIO, cast

from . import files
from .codec import Sequence, encode
from .models import JSON, Message, ToolCall, ToolResult
from .validation import MAX_BYTES, MAX_MESSAGES, InvalidChat


def _object(pairs: list[tuple[str, JSON]]) -> dict[str, JSON]:
    result: dict[str, JSON] = {}
    for key, value in pairs:
        if key in result:
            raise InvalidChat(f"duplicate JSON field: {key}")
        result[key] = value
    return result


def _constant(value: str) -> JSON:
    raise InvalidChat(f"non-finite JSON value: {value}")


def _decode(line: bytes) -> dict[str, JSON]:
    try:
        value = json.loads(line, object_pairs_hook=_object, parse_constant=_constant)
    except (ValueError, UnicodeError, RecursionError) as error:
        raise InvalidChat("existing log contains an invalid complete record") from error
    if not isinstance(value, dict):
        raise InvalidChat("a log record must be an object")
    return cast(dict[str, JSON], value)


def _recover(stream: BinaryIO, header: dict[str, JSON]) -> tuple[int, Sequence]:
    """Find the last committed prefix without accepting an uncommitted suffix."""
    if _decode(stream.readline(MAX_BYTES + 1)) != {"kind": "header", **header}:
        raise InvalidChat("log metadata changed; replace the chat with inbox.write")
    sequence = Sequence()
    pending: list[dict[str, JSON]] = []
    retained = 0
    while line := stream.readline(MAX_BYTES + 1):
        if not line.endswith(b"\n"):
            break
        record = _decode(line)
        if record.get("kind") == "message" and set(record) == {"kind", "message"}:
            message = record["message"]
            if not isinstance(message, dict):
                raise InvalidChat("existing log has an invalid message")
            pending.append(message)
            if len(sequence.ids) + len(pending) > MAX_MESSAGES:
                raise InvalidChat("existing log exceeds the message limit")
        elif record.get("kind") == "commit" and set(record) == {"kind", "messages"}:
            count = record["messages"]
            if type(count) is not int or count != len(sequence.ids) + len(pending):
                raise InvalidChat("existing log has an invalid commit count")
            for offset, message in enumerate(pending):
                if message.get("ordinal") != len(sequence.ids) + offset:
                    raise InvalidChat("existing log has an invalid message ordinal")
            sequence.prepare(pending)
            sequence.accept(pending)
            pending.clear()
            retained = stream.tell()
        else:
            raise InvalidChat("existing log has an unknown record")
    if retained == 0:
        raise InvalidChat(
            "existing log has no complete prefix; replace it with inbox.write"
        )
    return retained, sequence


class Log:
    """An open append writer, obtained through ``Inbox.append``.

    Each add commits its complete message or tool invocation. A failed write
    makes this handle unusable; reopening discards its uncommitted suffix.
    """

    def __init__(self, path: Path, header: dict[str, JSON]) -> None:
        self._version = header["version"]
        files.regular(path)
        if not path.exists():
            data = encode({"kind": "header", **header}) + b"\n"
            data += encode({"kind": "commit", "messages": 0}) + b"\n"
            files.replace(path, data)
        if path.stat().st_size > MAX_BYTES:
            raise InvalidChat("existing log exceeds 256 MiB")
        self._stream = path.open("r+b")
        self._failed = False
        try:
            self._retained, self._sequence = _recover(self._stream, header)
            self._stream.truncate(self._retained)
            self._stream.seek(self._retained)
        except (OSError, InvalidChat):
            self._stream.close()
            raise

    def add(self, message: Message | ToolCall | ToolResult) -> None:
        """Validate, append and sync one complete addition before returning."""
        if self._failed or self._stream.closed:
            raise InvalidChat(
                "log is closed or a write failed; reopen it before continuing"
            )
        if not isinstance(message, (Message, ToolCall, ToolResult)):
            raise InvalidChat("log.add needs a Message, ToolCall or ToolResult")
        records = self._sequence.prepare(message.records())
        if self._version == 1 and any("source" in record for record in records):
            raise InvalidChat("message provenance needs append(..., provenance=True)")
        data = b"".join(
            encode({"kind": "message", "message": record}) + b"\n" for record in records
        )
        data += (
            encode(
                {"kind": "commit", "messages": len(self._sequence.ids) + len(records)}
            )
            + b"\n"
        )
        if self._retained + len(data) > MAX_BYTES:
            raise InvalidChat("inbox file would exceed 256 MiB")
        try:
            self._stream.write(data)
            self._stream.flush()
            os.fsync(self._stream.fileno())
        except OSError:
            self._failed = True
            raise
        self._sequence.accept(records)
        self._retained += len(data)

    def contains(self, identity: str) -> bool:
        """Whether a stable message ID is in the committed prefix.

        Useful when rereading an append-only source. This checks identity,
        not content equality; sources that edit old messages must use write.
        """
        return identity in self._sequence.ids

    def __enter__(self) -> "Log":
        return self

    def __exit__(
        self,
        error_type: type[BaseException] | None,
        error: BaseException | None,
        traceback: TracebackType | None,
    ) -> None:
        self._stream.close()

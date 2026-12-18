"""Run a custom history reader over the same process protocol as Mash readers."""

import struct
import sys
from collections.abc import Callable, Iterable, Iterator
from pathlib import Path
from typing import Annotated, BinaryIO, Literal

from pydantic import BaseModel, ConfigDict, Field, TypeAdapter, ValidationError

from .codec import Sequence, decode_object, encode
from .models import JSON, Chat
from .validation import InvalidChat

VERSION = 1
FRAME = struct.Struct("<I")
MAX_FRAME = 32 * 1024 * 1024
BATCH_BYTES = 256 * 1024
MAX_BATCH_ROWS = 128


class WireModel(BaseModel):
    model_config = ConfigDict(extra="forbid", strict=True, frozen=True)


class Source(WireModel):
    """One stable source ID and the revision returned by the source reader."""

    key: str = Field(min_length=1, max_length=256)
    revision: str = Field(min_length=1, max_length=256)
    size_bytes: int | None = Field(default=None, ge=0)
    activity_ns: int | None = None


class Hello(WireModel):
    type: Literal["hello"]
    version: int


class Configure(WireModel):
    type: Literal["configure"]
    roots: list[str]
    authoritative: bool = False


class Scan(WireModel):
    type: Literal["scan"]
    request_id: int = Field(ge=0, le=2**64 - 1)
    sessions: list[str] | None = None


class Read(WireModel):
    type: Literal["read"]
    request_id: int = Field(ge=0, le=2**64 - 1)
    source: Source


class Watch(WireModel):
    type: Literal["watch"]
    enabled: bool


class Stop(WireModel):
    type: Literal["stop"]


type Request = Annotated[
    Hello | Configure | Scan | Read | Watch | Stop, Field(discriminator="type")
]
REQUEST = TypeAdapter[Request](Request)

type Discover = Callable[[tuple[Path, ...]], tuple[Iterable[Source], bool]]
type ReadChat = Callable[[tuple[Path, ...], Source], tuple[Source, Chat | None]]


def _read_exact(stream: BinaryIO, size: int) -> bytes:
    data = bytearray()
    while len(data) < size:
        part = stream.read(size - len(data))
        if not part:
            raise InvalidChat("connector input ended inside a frame")
        data.extend(part)
    return bytes(data)


def _request(reader: BinaryIO) -> Request | None:
    first = reader.read(1)
    if not first:
        return None
    (length,) = FRAME.unpack(first + _read_exact(reader, FRAME.size - 1))
    if not 0 < length <= MAX_FRAME:
        raise InvalidChat("invalid connector frame length")
    try:
        # The existing strict decoder rejects duplicate keys and nonfinite numbers.
        return REQUEST.validate_python(decode_object(_read_exact(reader, length)))
    except ValidationError as error:
        raise InvalidChat("invalid connector request") from error


def _write(writer: BinaryIO, payload: bytes) -> None:
    if not 0 < len(payload) <= MAX_FRAME:
        raise InvalidChat("connector message exceeds the frame limit")
    writer.write(FRAME.pack(len(payload)))
    writer.write(payload)


def _send(writer: BinaryIO, value: dict[str, JSON]) -> None:
    _write(writer, encode(value))


def _batches(chat: Chat) -> Iterator[list[bytes]]:
    sequence = Sequence()
    batch: list[bytes] = []
    size = 0
    for item in chat.messages:
        records = sequence.prepare(item.records())
        sequence.accept(records)
        for record in records:
            attachments = record.get("attachments")
            if isinstance(attachments, list) and any(
                isinstance(attachment, dict) and attachment.get("kind") == "file"
                for attachment in attachments
            ):
                raise InvalidChat("use embedded or external attachments over the pipe")
            data = encode(record)
            if batch and (
                size + len(data) > BATCH_BYTES or len(batch) == MAX_BATCH_ROWS
            ):
                yield batch
                batch = []
                size = 0
            batch.append(data)
            size += len(data) + 1
    if batch:
        yield batch


def _read_chat(
    writer: BinaryIO, request: Read, roots: tuple[Path, ...], read: ReadChat
) -> None:
    request_id = request.request_id
    try:
        actual, chat = read(roots, request.source)
        if actual != request.source:
            _send(
                writer,
                {
                    "type": "failed",
                    "request_id": request_id,
                    "reason": "source_changed",
                },
            )
            return
        if chat is not None:
            _send(
                writer,
                {"type": "chat", "request_id": request_id, "chat": chat.metadata()},
            )
            prefix = (
                encode({"type": "messages", "request_id": request_id})[:-1]
                + b',"rows":['
            )
            for rows in _batches(chat):
                _write(writer, prefix + b",".join(rows) + b"]}")
        _send(
            writer,
            {
                "type": "read_finished",
                "request_id": request_id,
                "source": actual.model_dump(mode="json"),
                "outcome": "empty" if chat is None else "complete",
            },
        )
    except (InvalidChat, OSError):
        _send(
            writer,
            {
                "type": "read_finished",
                "request_id": request_id,
                "source": request.source.model_dump(mode="json"),
                "outcome": "incomplete",
            },
        )


def serve(
    discover: Discover,
    read: ReadChat,
    *,
    reader: BinaryIO | None = None,
    writer: BinaryIO | None = None,
) -> None:
    """Serve scans and reads until Mash closes the pipe or asks the reader to stop.

    Discovery returns sources and a flag confirming coverage of the configured
    roots. Reading returns the observed revision and the chat at that revision.
    A missing chat removes that source's contribution. Raise InvalidChat or
    OSError for incomplete history to retain its last published version.
    Mash keeps the durable checkpoint. Connector diagnostics go to stderr.
    """
    reader = sys.stdin.buffer if reader is None else reader
    writer = sys.stdout.buffer if writer is None else writer
    first = _request(reader)
    if first is None:
        return
    if not isinstance(first, Hello) or first.version != VERSION:
        _send(writer, {"type": "failed", "reason": "incompatible_protocol"})
        writer.flush()
        return
    _send(writer, {"type": "hello", "version": VERSION, "watch": False})
    writer.flush()

    roots: tuple[Path, ...] | None = None
    while (request := _request(reader)) is not None and not isinstance(request, Stop):
        match request:
            case Configure(roots=paths):
                roots = tuple(Path(path) for path in paths)
                _send(writer, {"type": "configured"})
            case Scan(request_id=request_id, sessions=sessions) if roots is not None:
                try:
                    sources, complete = discover(roots)
                    if sessions is not None:
                        selected = set(sessions)
                        sources = (
                            source for source in sources if source.key in selected
                        )
                    for source in sources:
                        _send(
                            writer,
                            {
                                "type": "source",
                                "request_id": request_id,
                                "source": source.model_dump(mode="json"),
                            },
                        )
                    _send(
                        writer,
                        {
                            "type": "scan_finished",
                            "request_id": request_id,
                            "complete": complete,
                        },
                    )
                except (InvalidChat, OSError):
                    _send(
                        writer,
                        {
                            "type": "failed",
                            "request_id": request_id,
                            "reason": "read_failed",
                        },
                    )
            case Read() if roots is not None:
                _read_chat(writer, request, roots, read)
            case _:
                _send(writer, {"type": "failed", "reason": "invalid_configuration"})
        writer.flush()

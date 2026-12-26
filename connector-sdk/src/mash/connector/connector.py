"""Run a custom history reader over the same process protocol as Mash readers."""

import struct
from collections.abc import Callable, Iterable
from dataclasses import dataclass
from pathlib import Path
from typing import Annotated, BinaryIO, Literal, Protocol

from pydantic import BaseModel, ConfigDict, Field, TypeAdapter, ValidationError

from .chat import Chat
from .codec import decode_object, encode
from .models import JSON
from .validation import Identifier, InvalidChat, Revision

VERSION = 1
FRAME = struct.Struct("<I")
MAX_FRAME = 32 * 1024 * 1024
BATCH_BYTES = 256 * 1024
MAX_BATCH_ROWS = 128


class WireModel(BaseModel):
    model_config = ConfigDict(extra="forbid", strict=True, frozen=True)


class Source(WireModel):
    """One stable source ID and the revision returned by the source reader."""

    key: Identifier
    revision: Revision
    size_bytes: int | None = Field(default=None, ge=0, lt=2**63)
    activity_ns: int | None = Field(default=None, ge=0, lt=2**63)


class Hello(WireModel):
    type: Literal["hello"]
    version: int


class Configure(WireModel):
    type: Literal["configure"]
    roots: list[str]
    authoritative: bool = False


class ConfigureInbox(WireModel):
    type: Literal["configure_inbox"]
    roots: list[str]
    authoritative: bool
    retired_exporters: list[str]


class SetParseCache(WireModel):
    type: Literal["set_parse_cache"]
    directory: str


class Scan(WireModel):
    type: Literal["scan"]
    request_id: int = Field(ge=0, le=2**64 - 1)
    sessions: list[str] | None = None


class Read(WireModel):
    type: Literal["read"]
    request_id: int = Field(ge=0, le=2**64 - 1)
    source: Source


class PendingRead(WireModel):
    request_id: int = Field(ge=0, le=2**64 - 1)
    source: Source


class ReadBatch(WireModel):
    type: Literal["read_batch"]
    reads: list[PendingRead]


class ReadCurrent(WireModel):
    type: Literal["read_current"]
    reads: list[PendingRead]


class Watch(WireModel):
    type: Literal["watch"]
    enabled: bool


class WatchPush(WireModel):
    type: Literal["watch_push"]


class WaitForChange(WireModel):
    type: Literal["wait_for_change"]


class Stop(WireModel):
    type: Literal["stop"]


type Request = Annotated[
    Hello
    | Configure
    | ConfigureInbox
    | SetParseCache
    | Scan
    | Read
    | ReadBatch
    | ReadCurrent
    | Watch
    | WatchPush
    | WaitForChange
    | Stop,
    Field(discriminator="type"),
]
REQUEST = TypeAdapter[Request](Request)

type Discover = Callable[[tuple[Path, ...]], tuple[Iterable[Source], bool]]
type ReadResult = (
    tuple[Source, Chat | None] | tuple[Source, Chat | None, "ReadDiagnostics"]
)
type ReadChat = Callable[[tuple[Path, ...], Source], ReadResult]


type RecordIssueCategory = Literal[
    "io", "syntax", "data", "unexpected-eof", "unsupported-format"
]


@dataclass(kw_only=True)
class ReadDiagnostics:
    """Counters shaped like the Rust reader's ReadFinished diagnostics.

    ``first_record_issue`` uses the Rust ``RecordIssue`` wire shape:
    provider, source path, one-based line (zero for a whole-source issue),
    byte column, and a kebab-case category.  Diagnostics are content-free by
    construction: they name where a record failed, never what it said.
    """

    malformed_records: int = 0
    first_record_issue: dict[str, JSON] | None = None

    def record(
        self,
        *,
        provider: str,
        source: str,
        line: int,
        column: int,
        category: RecordIssueCategory,
    ) -> None:
        self.malformed_records += 1
        if self.first_record_issue is None:
            self.first_record_issue = {
                "provider": provider,
                "source": source,
                "line": line,
                "column": column,
                "category": category,
            }

    @property
    def outcome(self) -> Literal["empty", "incomplete", "complete"]:
        if self.malformed_records or self.first_record_issue is not None:
            return "incomplete"
        return "empty"

    def as_dict(self) -> dict[str, JSON]:
        return {
            "malformed_records": self.malformed_records,
            "first_record_issue": self.first_record_issue,
        }


@dataclass(frozen=True)
class RejectedRequest:
    """A complete frame whose request the SDK cannot honour as modelled."""

    request_id: int | None = None


def _read_exact(stream: BinaryIO, size: int) -> bytes:
    data = bytearray()
    while len(data) < size:
        part = stream.read(size - len(data))
        if not part:
            raise InvalidChat("connector input ended inside a frame")
        data.extend(part)
    return bytes(data)


def _request(reader: BinaryIO) -> Request | RejectedRequest | None:
    first = reader.read(1)
    if not first:
        return None
    (length,) = FRAME.unpack(first + _read_exact(reader, FRAME.size - 1))
    if not 0 < length <= MAX_FRAME:
        raise InvalidChat("invalid connector frame length")
    payload = _read_exact(reader, length)
    try:
        # The existing strict decoder rejects duplicate keys and nonfinite numbers.
        return REQUEST.validate_python(decode_object(payload))
    except (ValidationError, InvalidChat):
        # The frame was complete, so its boundary is known and the serve loop
        # can reject this one request and continue.  An unmodelled host
        # request must never kill the connector for every source it serves.
        request_id: int | None = None
        try:
            raw = decode_object(payload)
        except InvalidChat:
            raw = {}
        candidate = raw.get("request_id")
        if isinstance(candidate, int) and not isinstance(candidate, bool):
            request_id = candidate
        return RejectedRequest(request_id=request_id)


class Sink(Protocol):
    """The output side of the pipe: anything that takes whole frames."""

    def write(self, data: bytes, /) -> object: ...

    def flush(self) -> object: ...


def _write(writer: Sink, payload: bytes) -> None:
    if not 0 < len(payload) <= MAX_FRAME:
        raise InvalidChat("connector message exceeds the frame limit")
    # One write per frame: the push watcher shares this pipe from its own
    # thread, and a frame must never be split by another.
    writer.write(FRAME.pack(len(payload)) + payload)


def _send(writer: Sink, value: dict[str, JSON]) -> None:
    _write(writer, encode(value))

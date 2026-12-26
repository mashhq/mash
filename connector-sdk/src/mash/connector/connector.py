"""Run a custom history reader over the same process protocol as Mash readers."""

import struct
import sys
from collections.abc import Callable, Iterable, Iterator
from dataclasses import dataclass
from pathlib import Path
from typing import Annotated, BinaryIO, Literal

from pydantic import BaseModel, ConfigDict, Field, TypeAdapter, ValidationError

from .codec import Sequence, decode_object, encode
from .models import JSON, Chat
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
    writer: BinaryIO,
    request: Read,
    roots: tuple[Path, ...],
    read: ReadChat,
    *,
    current: bool = False,
) -> None:
    request_id = request.request_id
    try:
        result = read(roots, request.source)
    except Exception:  # noqa: BLE001 - one bad read must not kill the connector.
        # The Rust reader answers a hard parse failure with a `failed`
        # event (Failure::ReadFailed); a bare `read_finished` would claim
        # an incomplete read that never happened. Diagnostics-bearing
        # reads return normally and finish incomplete below.
        _send(
            writer,
            {
                "type": "failed",
                "request_id": request_id,
                "reason": "read_failed",
            },
        )
        return
    if len(result) == 3:
        actual, chat, diagnostics = result
    else:
        actual, chat = result
        diagnostics = ReadDiagnostics()
    stale = actual.key != request.source.key if current else actual != request.source
    if stale:
        _send(
            writer,
            {
                "type": "failed",
                "request_id": request_id,
                "reason": "source_changed",
            },
        )
        return
    try:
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
        finished: dict[str, JSON] = {
            "type": "read_finished",
            "request_id": request_id,
            "source": actual.model_dump(mode="json"),
            "outcome": (
                "incomplete"
                if diagnostics.malformed_records
                or diagnostics.first_record_issue is not None
                else "empty"
                if chat is None
                else "complete"
            ),
        }
        if diagnostics.malformed_records or diagnostics.first_record_issue is not None:
            finished["malformed_records"] = diagnostics.malformed_records
            if diagnostics.first_record_issue is not None:
                finished["first_record_issue"] = diagnostics.first_record_issue
        _send(writer, finished)
    except Exception:  # noqa: BLE001 - the returned chat failed SDK validation.
        # The callback returned a chat the SDK cannot encode (its own
        # validation, e.g. duplicate message ids). Rust's types rule
        # this shape out before emission; the SDK answers incomplete
        # so the host keeps the source's last published revision.
        _send(
            writer,
            {
                "type": "read_finished",
                "request_id": request_id,
                "source": actual.model_dump(mode="json"),
                "outcome": "incomplete",
            },
        )


def serve(
    discover: Discover,
    read: ReadChat,
    *,
    reader: BinaryIO | None = None,
    writer: BinaryIO | None = None,
    on_configure: Callable[[tuple[Path, ...], bool], None] | None = None,
    read_batch: bool = False,
    read_current: bool = False,
) -> None:
    """Serve scans and reads until Mash closes the pipe or asks the reader to stop.

    Discovery returns sources and a flag confirming coverage of the configured
    roots. Reading returns the observed revision and the chat at that revision.
    A missing chat removes that source's contribution. Report partial
    history by returning ReadDiagnostics with the chat; the read finishes
    incomplete. Raise from the read callback only for a hard failure: the
    loop answers `failed`/`read_failed`, exactly as the Rust reader does,
    and nothing is published for that read. Mash keeps the durable
    checkpoint. Connector diagnostics go to stderr.

    ``on_configure`` receives the configured roots and the host's
    ``authoritative`` flag whenever configuration arrives. ``read_batch`` and
    ``read_current`` opt into the host's batch and current-revision reads;
    both are served in request order with per-read isolation, and are only
    advertised in the hello when enabled.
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
    hello: dict[str, JSON] = {"type": "hello", "version": VERSION, "watch": False}
    if read_batch:
        hello["read_batch"] = True
    if read_current:
        hello["read_current"] = True
    _send(writer, hello)
    writer.flush()

    roots: tuple[Path, ...] | None = None
    while (request := _request(reader)) is not None and not isinstance(request, Stop):
        match request:
            case RejectedRequest(request_id=request_id):
                failure: dict[str, JSON] = {
                    "type": "failed",
                    "reason": "invalid_configuration",
                }
                if request_id is not None:
                    failure["request_id"] = request_id
                _send(writer, failure)
            case Configure(roots=paths, authoritative=authoritative):
                configured = tuple(Path(path) for path in paths)
                if on_configure is not None:
                    try:
                        on_configure(configured, authoritative)
                    except Exception:  # noqa: BLE001 - refusal, not death.
                        _send(
                            writer,
                            {"type": "failed", "reason": "invalid_configuration"},
                        )
                        writer.flush()
                        continue
                roots = configured
                _send(writer, {"type": "configured"})
            case ReadBatch(reads=reads) if roots is not None and read_batch:
                for pending in reads:
                    _read_chat(
                        writer,
                        Read(
                            type="read",
                            request_id=pending.request_id,
                            source=pending.source,
                        ),
                        roots,
                        read,
                    )
            case ReadCurrent(reads=reads) if roots is not None and read_current:
                for pending in reads:
                    _read_chat(
                        writer,
                        Read(
                            type="read",
                            request_id=pending.request_id,
                            source=pending.source,
                        ),
                        roots,
                        read,
                        current=True,
                    )
            case SetParseCache():
                # The SDK does not yet participate in the host parse cache.
                # Report that honestly instead of dying on the request.
                _send(
                    writer,
                    {"type": "parse_cache_configured", "enabled": False},
                )
            case Scan(request_id=request_id) if roots is None:
                _send(
                    writer,
                    {
                        "type": "failed",
                        "request_id": request_id,
                        "reason": "invalid_configuration",
                    },
                )
            case Read(request_id=request_id) if roots is None:
                _send(
                    writer,
                    {
                        "type": "failed",
                        "request_id": request_id,
                        "reason": "invalid_configuration",
                    },
                )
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
                except Exception:  # noqa: BLE001 - a scan failure is one request.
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
                # Modelled but unsupported by this serving API (configure_inbox,
                # read_batch, read_current, watch, watch_push, wait_for_change):
                # the SDK advertises none of those capabilities in its hello,
                # so a host that sends one gets a correlated refusal, never a
                # dead connector.
                _send(writer, {"type": "failed", "reason": "invalid_configuration"})
        writer.flush()

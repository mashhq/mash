"""Serve layer split from connector for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

import sys
import threading
from collections.abc import Callable, Iterator
from pathlib import Path
from typing import BinaryIO, cast

from .chat import Chat
from .codec import Sequence, encode
from .connector import (
    BATCH_BYTES,
    MAX_BATCH_ROWS,
    VERSION,
    Configure,
    Discover,
    Hello,
    Read,
    ReadBatch,
    ReadChat,
    ReadCurrent,
    ReadDiagnostics,
    RejectedRequest,
    Scan,
    SetParseCache,
    Stop,
    WatchPush,
    _request,
    _send,
    _write,
)
from .models import JSON
from .watch import WATCH_INTERVAL, PushWatch, plain_roots


class _Frames:
    """Serialize whole-frame writes from the serve loop and the watch thread."""

    def __init__(self, inner: BinaryIO) -> None:
        self._inner = inner
        self._lock = threading.Lock()

    def write(self, data: bytes) -> int:
        with self._lock:
            return self._inner.write(data)

    def flush(self) -> None:
        with self._lock:
            self._inner.flush()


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
            metadata = chat.metadata()
            metadata["lineage"] = chat.lineage if chat.lineage is not None else {}
            if chat.enrichment is not None:
                metadata["enrichment"] = chat.enrichment
            _send(
                writer,
                {"type": "chat", "request_id": request_id, "chat": metadata},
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
    watch_push: bool = True,
    watch_interval: float = WATCH_INTERVAL,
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

    ``watch_push`` (on by default) advertises push watching. When the host
    subscribes, every configured root must be a regular file or a directory
    (or not exist yet); the loop then polls the plain-file stamps under the
    roots every ``watch_interval`` seconds and pushes ``changed`` when one
    moves, or ``watch_stopped`` when the roots can no longer be stamped. Any
    other root refuses the subscription and the host keeps polling. Pass
    ``watch_push=False`` for a reader whose changes plain-file stamps under
    its roots cannot see.
    """
    reader = sys.stdin.buffer if reader is None else reader
    writer = cast(BinaryIO, _Frames(sys.stdout.buffer if writer is None else writer))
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
    if watch_push:
        hello["watch_push"] = True
    _send(writer, hello)
    writer.flush()

    def push(event: dict[str, JSON]) -> None:
        _send(writer, event)
        writer.flush()

    roots: tuple[Path, ...] | None = None
    watch: PushWatch | None = None
    try:
        while (request := _request(reader)) is not None and not isinstance(
            request, Stop
        ):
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
                    if watch is not None:
                        watch.retarget(roots)
                    _send(writer, {"type": "configured"})
                case WatchPush() if watch_push and roots is not None:
                    if watch is None:
                        if not plain_roots(roots):
                            _send(
                                writer,
                                {"type": "failed", "reason": "invalid_configuration"},
                            )
                            writer.flush()
                            continue
                        # The baseline exists before the host hears
                        # `watching`, so no change after it is missed.
                        watch = PushWatch(roots, push, interval=watch_interval)
                        _send(writer, {"type": "watching"})
                        writer.flush()
                        watch.start()
                        continue
                    # A repeated subscription keeps the one watch it has.
                    _send(writer, {"type": "watching"})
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
                case Scan() if roots is not None:
                    _scan(writer, discover, roots, request.request_id, request.sessions)
                case Read() if roots is not None:
                    _read_chat(writer, request, roots, read)
                case _:
                    # Modelled but unsupported by this serving API
                    # (configure_inbox, watch, wait_for_change, and any
                    # capability this serve was not asked to advertise, or
                    # watch_push before configure): a correlated refusal,
                    # never a dead connector.
                    _send(writer, {"type": "failed", "reason": "invalid_configuration"})
            writer.flush()
    finally:
        if watch is not None:
            watch.stop()


def _scan(
    writer: BinaryIO,
    discover: Discover,
    roots: tuple[Path, ...],
    request_id: int,
    sessions: list[str] | None,
) -> None:
    try:
        sources, complete = discover(roots)
        if sessions is not None:
            selected = set(sessions)
            sources = (source for source in sources if source.key in selected)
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

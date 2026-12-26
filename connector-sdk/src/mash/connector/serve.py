"""Serve layer split from connector for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

import sys
import threading
from collections.abc import Callable, Iterator
from pathlib import Path
from typing import BinaryIO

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
    Request,
    Scan,
    SetParseCache,
    Stop,
    WatchPush,
    _request,
    _send,
    _write,
)
from .models import JSON
from .watch import WATCH_INTERVAL, PushWatch, watchable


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


class _Session:
    """The serve loop's state after the hello: roots, options and the watch."""

    def __init__(
        self,
        writer: BinaryIO,
        discover: Discover,
        read: ReadChat,
        on_configure: Callable[[tuple[Path, ...], bool], None] | None,
        *,
        read_batch: bool,
        read_current: bool,
        watch_push: bool,
        watch_interval: float,
    ) -> None:
        self.writer = writer
        self.discover = discover
        self.read = read
        self.on_configure = on_configure
        self.read_batch = read_batch
        self.read_current = read_current
        self.watch_push = watch_push
        self.watch_interval = watch_interval
        self.roots: tuple[Path, ...] | None = None
        # Held for every callback and frame write. The watch thread takes it
        # too, so a poll never races a request and frames never interleave.
        self.lock = threading.Lock()
        self.watch: PushWatch | None = None

    def subscribe(self) -> None:
        """Answer ``watch_push``: ``watching`` and a running poll, or a refusal."""

        if self.watch is not None and self.watch.active:
            _send(self.writer, {"type": "watching"})
            return
        roots = self.roots
        if roots is None or not watchable(roots):
            _send(self.writer, {"type": "failed", "reason": "invalid_configuration"})
            return
        # `watching` is flushed before the lock the poll needs is released,
        # so no `changed` can precede it on the pipe. The baseline discovery
        # runs on the poll thread: the host bounds startup, and a large
        # history must not turn a slow first scan into a failed connector.
        _send(self.writer, {"type": "watching"})
        self.watch = PushWatch(
            self.writer,
            self.lock,
            self.discover,
            lambda: self.roots,
            self.watch_interval,
        )
        self.watch.start()

    def handle(self, request: Request | RejectedRequest) -> None:
        writer = self.writer
        roots = self.roots
        read = self.read
        discover = self.discover
        on_configure = self.on_configure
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
                        return
                self.roots = configured
                _send(writer, {"type": "configured"})
            case ReadBatch(reads=reads) if roots is not None and self.read_batch:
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
            case ReadCurrent(reads=reads) if roots is not None and self.read_current:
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
            case WatchPush() if self.watch_push:
                self.subscribe()
            case _:
                # Modelled but unsupported by this serving API (configure_inbox,
                # watch, wait_for_change, and opt-in requests not enabled): the
                # hello does not advertise them, so a host that sends one gets
                # a refusal, never a dead connector.
                _send(writer, {"type": "failed", "reason": "invalid_configuration"})
        writer.flush()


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

    ``watch_push`` (on by default) advertises push watching. A
    ``watch_push`` request is accepted when every configured root is a
    plain file or directory (or does not exist yet): the loop answers
    ``watching`` and then polls ``discover`` every ``watch_interval``
    seconds, emitting ``changed`` whenever a reported source stamp moves
    and ``watch_stopped`` if discovery fails or the roots stop being
    watchable. Other roots are refused with ``invalid_configuration``,
    which the host treats as "no watch here". Pass ``watch_push=False``
    for a reader whose discovery is too costly to poll.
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
    if watch_push:
        hello["watch_push"] = True
    _send(writer, hello)
    writer.flush()

    session = _Session(
        writer,
        discover,
        read,
        on_configure,
        read_batch=read_batch,
        read_current=read_current,
        watch_push=watch_push,
        watch_interval=watch_interval,
    )
    try:
        while True:
            request = _request(reader)
            if request is None or isinstance(request, Stop):
                break
            with session.lock:
                session.handle(request)
    finally:
        if session.watch is not None:
            session.watch.stop()

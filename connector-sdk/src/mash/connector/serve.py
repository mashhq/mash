"""Serve layer split from connector for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

import sys
from collections.abc import Callable, Iterator
from dataclasses import dataclass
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
    Scan,
    SetParseCache,
    Sink,
    Stop,
    WatchPush,
    _request,
    _send,
    _write,
)
from .models import JSON
from .watch import DEFAULT_INTERVAL, LockedWriter, Watcher, plain_roots


@dataclass
class _Watching:
    """The live push subscription, owned by `serve` so it always stops."""

    watcher: Watcher | None = None

    @property
    def active(self) -> bool:
        if self.watcher is not None and not self.watcher.alive:
            # The poll ended on its own (it reported watch_stopped).
            self.watcher.stop()
            self.watcher = None
        return self.watcher is not None

    def stop(self) -> None:
        if self.watcher is not None:
            self.watcher.stop()
            self.watcher = None


def _refuse_watch(writer: Sink) -> None:
    _send(writer, {"type": "failed", "reason": "invalid_configuration"})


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
    writer: Sink,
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
    watch_interval: float = DEFAULT_INTERVAL,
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

    ``watch_push`` (on by default) advertises push watching: on the host's
    ``watch_push`` request the loop polls the stamps of every file under the
    configured roots each ``watch_interval`` seconds and emits ``changed``
    when one moves, interleaved with scan and read replies. Roots must be
    regular files or directories (an absent root is watched for its
    appearance); otherwise the subscription is refused. Turn it off for a
    reader whose roots are not filesystem paths it reads.
    """
    reader = sys.stdin.buffer if reader is None else reader
    output = sys.stdout.buffer if writer is None else writer
    watching = _Watching()
    try:
        _serve(
            discover,
            read,
            reader,
            LockedWriter(output),
            watching,
            on_configure=on_configure,
            read_batch=read_batch,
            read_current=read_current,
            watch_push=watch_push,
            watch_interval=watch_interval,
        )
    finally:
        watching.stop()


def _serve(
    discover: Discover,
    read: ReadChat,
    reader: BinaryIO,
    writer: LockedWriter,
    watching: _Watching,
    *,
    on_configure: Callable[[tuple[Path, ...], bool], None] | None,
    read_batch: bool,
    read_current: bool,
    watch_push: bool,
    watch_interval: float,
) -> None:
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
                if watching.active and watching.watcher is not None:
                    try:
                        if not plain_roots(configured):
                            raise OSError("watched roots are not files or folders")
                        watching.watcher.retarget(configured)
                    except Exception:  # noqa: BLE001 - a lost watch, not death.
                        # The new roots cannot be polled: end the subscription
                        # the way the protocol does, then acknowledge.
                        watching.stop()
                        _send(writer, {"type": "watch_stopped"})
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
            case WatchPush() if watch_push and roots is not None:
                if watching.active:
                    # Already subscribed: acknowledge without a second poll.
                    _send(writer, {"type": "watching"})
                elif not plain_roots(roots):
                    _refuse_watch(writer)
                else:
                    try:
                        watcher = Watcher(writer, roots, interval=watch_interval)
                    except Exception:  # noqa: BLE001 - refusal, not death.
                        _refuse_watch(writer)
                    else:
                        # Acknowledge before the first poll can emit `changed`.
                        _send(writer, {"type": "watching"})
                        writer.flush()
                        watching.watcher = watcher
                        watcher.start()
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
                # Modelled but unsupported here (configure_inbox, watch,
                # wait_for_change, or a capability this reader did not
                # advertise / a watch_push before configure): a host that
                # sends one gets a refusal, never a dead connector.
                _send(writer, {"type": "failed", "reason": "invalid_configuration"})
        writer.flush()

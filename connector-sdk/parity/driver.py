"""A tolerant framed-protocol driver for the parity harness.

Unlike ``tools/connector_canary_read.py`` — a canary client that fails fast
on any reader complaint, because a canary wants a binary answer — this
driver records *everything* a reader does: ``failed`` events, incomplete
outcomes, malformed-record diagnostics, partial scans. A parity diff is
only meaningful when both sides' failures are data, so nothing a reader
reports is ever raised here; only transport death (a closed pipe, a dead
process) ends a run, and that is recorded too.
"""

from __future__ import annotations

import json
import struct
import subprocess
import time
from dataclasses import dataclass, field
from pathlib import Path

FRAME = struct.Struct("<I")
MAX_FRAME = 32 * 1024 * 1024
PROTOCOL_VERSION = 1


@dataclass
class ScanOutcome:
    sources: list[dict] = field(default_factory=list)
    complete: bool | None = None
    failure: str | None = None


@dataclass
class ReadOutcome:
    source_key: str
    source_echo: dict | None = None
    chat: dict | None = None
    rows: list[dict] = field(default_factory=list)
    outcome: str | None = None
    malformed_records: int = 0
    first_record_issue: dict | None = None
    failure: str | None = None


@dataclass
class ReaderRun:
    argv: list[str]
    scan: ScanOutcome = field(default_factory=ScanOutcome)
    reads: list[ReadOutcome] = field(default_factory=list)
    transport_error: str | None = None
    wall_seconds: float = 0.0


class _Pipe:
    def __init__(self, argv: list[str]) -> None:
        self.process = subprocess.Popen(
            argv,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
        )
        assert self.process.stdin is not None
        assert self.process.stdout is not None
        self.input = self.process.stdin
        self.output = self.process.stdout

    def send(self, **fields: object) -> None:
        data = json.dumps(fields).encode()
        self.input.write(FRAME.pack(len(data)) + data)
        self.input.flush()

    def receive(self) -> dict | None:
        header = self.output.read(FRAME.size)
        if len(header) != FRAME.size:
            return None
        (size,) = FRAME.unpack(header)
        if not 0 < size <= MAX_FRAME:
            return None
        data = self.output.read(size)
        if len(data) != size:
            return None
        event = json.loads(data)
        return event if isinstance(event, dict) else None

    def close(self) -> None:
        try:
            self.send(type="stop")
        except (BrokenPipeError, OSError):
            pass
        try:
            self.input.close()
        except OSError:
            pass
        try:
            self.process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait(timeout=5)


def run_reader(
    argv: list[str],
    roots: list[Path],
    *,
    authoritative: bool = True,
    read_sources: bool = True,
) -> ReaderRun:
    """Drive one reader process through hello/configure/scan/read/stop.

    Every event is captured into the returned run; a reader that fails a
    scan, refuses a read, or dies mid-stream produces a partial run with
    the failure recorded, never an exception.
    """

    run = ReaderRun(argv=argv)
    started = time.monotonic()
    pipe: _Pipe | None = None
    try:
        pipe = _Pipe(argv)
        pipe.send(type="hello", version=PROTOCOL_VERSION)
        hello = pipe.receive()
        if hello is None or hello.get("version") != PROTOCOL_VERSION:
            run.transport_error = "no compatible hello from reader"
            return run
        pipe.send(
            type="configure",
            roots=[str(root) for root in roots],
            authoritative=authoritative,
        )
        configured = pipe.receive()
        if configured is None or configured.get("type") != "configured":
            run.scan.failure = (
                configured.get("reason")
                if isinstance(configured, dict)
                else "configure refused"
            )
            return run
        pipe.send(type="scan", request_id=1)
        while True:
            event = pipe.receive()
            if event is None:
                run.transport_error = "reader closed the pipe during scan"
                return run
            if event.get("type") == "failed":
                run.scan.failure = str(event.get("reason"))
                break
            if event.get("type") == "scan_finished":
                run.scan.complete = bool(event.get("complete"))
                break
            if event.get("type") == "source" and isinstance(event.get("source"), dict):
                run.scan.sources.append(event["source"])
        if read_sources:
            for index, source in enumerate(run.scan.sources):
                run.reads.append(_read_one(pipe, source, request_id=2 + index))
    except (BrokenPipeError, OSError) as error:
        run.transport_error = f"{error.__class__.__name__}: {error}"
    finally:
        run.wall_seconds = time.monotonic() - started
        if pipe is not None:
            pipe.close()
    return run


def _read_one(pipe: _Pipe, source: dict, request_id: int) -> ReadOutcome:
    outcome = ReadOutcome(source_key=str(source.get("key")))
    try:
        pipe.send(type="read", request_id=request_id, source=source)
    except (BrokenPipeError, OSError) as error:
        outcome.failure = f"transport: {error.__class__.__name__}"
        return outcome
    while True:
        event = pipe.receive()
        if event is None:
            outcome.failure = "reader closed the pipe during read"
            return outcome
        kind = event.get("type")
        if kind == "failed":
            outcome.failure = str(event.get("reason"))
            return outcome
        if kind == "chat" and isinstance(event.get("chat"), dict):
            outcome.chat = event["chat"]
        elif kind == "messages" and isinstance(event.get("rows"), list):
            outcome.rows.extend(event["rows"])
        elif kind == "read_finished":
            outcome.source_echo = event.get("source")
            outcome.outcome = event.get("outcome")
            malformed = event.get("malformed_records")
            outcome.malformed_records = malformed if isinstance(malformed, int) else 0
            issue = event.get("first_record_issue")
            outcome.first_record_issue = issue if isinstance(issue, dict) else None
            return outcome

"""Read synthetic sessions through the bundled connector's framed protocol."""

from __future__ import annotations

import json  # Framed JSON belongs to the Rust connector. Keep this probe dependency-free.
import struct
import subprocess
from collections.abc import Generator
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
from typing import TypedDict, cast

FIRST = "MASH_CANARY_FIRST"
SECOND = "MASH_CANARY_SECOND"
VALUE = "MASH_CANARY_READ_VALUE_7831"
MAX_FRAME = 32 * 1024 * 1024
MAX_SOURCES = 32
MAX_MESSAGES = 1_000


class CanaryFailure(Exception):
    """A diagnostic safe to publish without transcript text or local paths."""


class Activity(TypedDict, total=False):
    tool_calls: list[dict[str, object]]
    tool_results: list[dict[str, object]]


class Message(TypedDict):
    id: str
    role: str
    content: str
    dialogue_text: str | None


class MessageWithTools(Message, total=False):
    tools: Activity


@dataclass
class Snapshot:
    chat_id: str
    rows: list[MessageWithTools]


class Reader:
    def __init__(self, process: subprocess.Popen[bytes]) -> None:
        assert process.stdin is not None and process.stdout is not None
        self.input = process.stdin
        self.output = process.stdout

    def send(self, **fields: object) -> None:
        data = json.dumps(fields).encode()
        self.input.write(struct.pack("<I", len(data)) + data)
        self.input.flush()

    def receive(self) -> dict[str, object]:
        header = self.output.read(4)
        if len(header) != 4:
            raise CanaryFailure("Reader closed the pipe before completing the request")
        (size,) = struct.unpack("<I", header)
        if not 0 < size <= MAX_FRAME:
            raise CanaryFailure("Reader supplied an invalid frame length")
        data = self.output.read(size)
        if len(data) != size:
            raise CanaryFailure("Reader closed the pipe inside a frame")
        event = json.loads(data)
        if not isinstance(event, dict):
            raise CanaryFailure("Reader supplied an invalid event")
        if event.get("type") == "failed":
            reason = event.get("reason")
            known = {
                "incompatible_protocol",
                "invalid_configuration",
                "source_changed",
                "read_failed",
            }
            raise CanaryFailure(
                f"Reader reported {reason if isinstance(reason, str) and reason in known else 'failure'}"
            )
        return cast(dict[str, object], event)

    def scan(self, roots: list[Path], version: int) -> list[dict[str, object]]:
        self.send(type="hello", version=version)
        if self.receive().get("version") != version:
            raise CanaryFailure("Reader protocol version mismatch")
        self.send(
            type="configure", roots=[str(path) for path in roots], authoritative=True
        )
        if self.receive().get("type") != "configured":
            raise CanaryFailure("Reader did not accept the synthetic history roots")
        self.send(type="scan", request_id=1)
        sources = []
        while True:
            event = self.receive()
            if event.get("request_id") != 1:
                raise CanaryFailure("Unexpected scan event request ID")
            if event.get("type") == "scan_finished":
                if event.get("complete") is not True:
                    raise CanaryFailure("Reader reported incomplete discovery")
                return sources
            source = event.get("source")
            if event.get("type") != "source" or not isinstance(source, dict):
                raise CanaryFailure("Unexpected scan event")
            sources.append(cast(dict[str, object], source))
            if len(sources) > MAX_SOURCES:
                raise CanaryFailure("Too many sources for a disposable canary profile")

    def read(self, source: dict[str, object], request: int) -> Snapshot | None:
        self.send(type="read", request_id=request, source=source)
        chat_id = None
        rows: list[MessageWithTools] = []
        while True:
            event = self.receive()
            if event.get("request_id") != request:
                raise CanaryFailure("Unexpected read event request ID")
            match event:
                case {"type": "chat", "chat": {"id": str(identifier)}} if (
                    chat_id is None
                ):
                    chat_id = identifier
                case {"type": "messages", "rows": list(batch)} if chat_id is not None:
                    if len(rows) + len(batch) > MAX_MESSAGES:
                        raise CanaryFailure(
                            "Too many messages for a disposable canary session"
                        )
                    rows.extend(cast(list[MessageWithTools], batch))
                case {"type": "read_finished", "outcome": outcome, "source": observed}:
                    if (
                        observed != source
                        or event.get("malformed_records")
                        or event.get("first_record_issue")
                    ):
                        raise CanaryFailure(
                            "Reader reported malformed or changed native history"
                        )
                    if outcome == "empty" and chat_id is None:
                        return None
                    if outcome != "complete" or not chat_id or not rows:
                        raise CanaryFailure(
                            "Reader reported an incomplete native session"
                        )
                    return Snapshot(chat_id, rows)
                case _:
                    raise CanaryFailure("Unexpected read event")


@contextmanager
def worker(
    binary: Path, provider: str
) -> Generator[tuple[Reader, subprocess.Popen[bytes]]]:
    # Diagnostics can include native paths. The scheduled job publishes only
    # the fixed errors above. A local operator can rerun the reader with tracing.
    with subprocess.Popen(
        [binary, provider],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
    ) as process:
        try:
            yield Reader(process), process
        finally:
            if process.poll() is None:
                process.kill()


def snapshot(binary: Path, provider: str, roots: list[Path], version: int) -> Snapshot:
    with worker(binary, provider) as (reader, process):
        sources = reader.scan(roots, version)
        matches = []
        for request, source in enumerate(sources, start=2):
            chat = reader.read(source, request)
            if chat is not None and any(
                row["role"] == "user" and FIRST in dialogue(row) for row in chat.rows
            ):
                matches.append(chat)
        reader.send(type="stop")
        reader.input.close()
        if reader.output.read(1) != b"":
            raise CanaryFailure("Reader returned an unexpected event after stop")
        if process.wait(timeout=5) != 0:
            raise CanaryFailure("Reader exited with an error after stop")
    if len(matches) != 1:
        raise CanaryFailure(
            "Expected exactly one session with the synthetic first prompt"
        )
    return matches[0]


def dialogue(row: Message) -> str:
    value = row.get("dialogue_text")
    return row["content"] if value is None else value


def prompt_id(chat: Snapshot, marker: str) -> str:
    matches = [
        row["id"]
        for row in chat.rows
        if row["role"] == "user" and marker in dialogue(row)
    ]
    if len(matches) != 1 or not matches[0]:
        raise CanaryFailure(f"Expected one native user message for {marker}")
    return matches[0]


def verify(before: Snapshot, after: Snapshot, *, records_tools: bool) -> None:
    first = prompt_id(before, FIRST)
    if before.chat_id != after.chat_id or first != prompt_id(after, FIRST):
        raise CanaryFailure("Native chat or first prompt identity changed on resume")
    second = prompt_id(after, SECOND)
    if second == first or any(row["id"] == second for row in before.rows):
        raise CanaryFailure("The follow-up did not retain a distinct native identity")
    if not any(
        row["role"] == "assistant" and VALUE in dialogue(row) for row in before.rows
    ):
        raise CanaryFailure(
            "Native history omitted the initial assistant answer containing the file value"
        )
    previous_answers = {
        row["id"]
        for row in before.rows
        if row["role"] == "assistant" and VALUE in dialogue(row)
    }
    if not previous_answers.issubset({row["id"] for row in after.rows}):
        raise CanaryFailure(
            "A prior assistant answer lost its native identity on resume"
        )
    after_reply = False
    after_first = False
    for row in after.rows:
        if row["id"] == first:
            after_first = True
        elif row["id"] == second:
            after_reply = after_first
        elif after_reply and row["role"] == "assistant" and VALUE in dialogue(row):
            break
    else:
        raise CanaryFailure("Native history omitted the resumed assistant answer")
    if not records_tools:
        return
    if not linked_read_results(before) & linked_read_results(after):
        raise CanaryFailure(
            "Native history omitted a linked tool call and result containing the file value"
        )


def linked_read_results(chat: Snapshot) -> set[tuple[str, str]]:
    calls = {
        call.get("call_id")
        for row in chat.rows
        for call in row.get("tools", {}).get("tool_calls", [])
        if isinstance(call.get("call_id"), str)
    }
    return {
        (call_id, row["id"])
        for row in chat.rows
        if VALUE in row["content"]
        for result in row.get("tools", {}).get("tool_results", [])
        if isinstance(call_id := result.get("call_id"), str) and call_id in calls
    }

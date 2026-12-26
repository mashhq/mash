"""Unit tests for the parity harness itself (L0 for the harness)."""

from __future__ import annotations

import sys
from pathlib import Path

from parity.driver import ReaderRun, ReadOutcome, ScanOutcome, run_reader
from parity.record import build_record
from parity.verdict import judge

FAKE_READER = """
import json, struct, sys

def send(value):
    data = json.dumps(value).encode()
    sys.stdout.buffer.write(struct.pack("<I", len(data)) + data)
    sys.stdout.buffer.flush()

def receive():
    header = sys.stdin.buffer.read(4)
    (size,) = struct.unpack("<I", header)
    return json.loads(sys.stdin.buffer.read(size))

while True:
    request = receive()
    kind = request.get("type")
    if kind == "hello":
        send({"type": "hello", "version": 1, "watch": False})
    elif kind == "configure":
        send({"type": "configured"})
    elif kind == "scan":
        send({"type": "source", "request_id": 1, "source": {
            "key": "abc", "revision": "", "size_bytes": 3, "activity_ns": 1}})
        send({"type": "scan_finished", "request_id": 1, "complete": False})
    elif kind == "read":
        send({"type": "failed", "request_id": request["request_id"],
              "reason": "read_failed"})
    elif kind == "stop":
        break
"""


def _fake_argv(tmp_path: Path) -> list[str]:
    script = tmp_path / "fake_reader.py"
    script.write_text(FAKE_READER)
    return [sys.executable, str(script)]


def test_driver_records_failures_without_raising(tmp_path: Path) -> None:
    run = run_reader(_fake_argv(tmp_path), [tmp_path])
    assert run.transport_error is None
    assert run.scan.complete is False
    assert len(run.scan.sources) == 1
    assert run.reads[0].failure == "read_failed"


def _record(store: str, dialogue: str, content: str = "hello") -> dict:
    run = ReaderRun(argv=[])
    run.scan = ScanOutcome(
        sources=[{"key": "k", "revision": "", "size_bytes": 1}], complete=True
    )
    read = ReadOutcome(source_key="k", outcome="complete")
    read.chat = {"id": "chat-1", "title": None}
    read.rows = [
        {
            "id": "m1",
            "context": {"kind": "root"},
            "role": "user",
            "content": content,
            "dialogue_text": dialogue,
            "created_at": 1,
            "tools": {},
        }
    ]
    run.reads = [read]
    return build_record("antigravity", store, run, "/stage")


def test_tg006_dialogue_diff_is_a_defect_fix() -> None:
    rust = _record("defect-tg006", "")
    python = _record("defect-tg006", "hello")
    verdict = judge(rust, python)
    assert verdict.verdict == "PASS"
    assert all(diff.classification == "defect-fix" for diff in verdict.diffs)


def test_tg007_whole_source_loss_is_a_defect_fix() -> None:
    rust_run = ReaderRun(argv=[])
    rust_run.scan = ScanOutcome(complete=None, failure="read_failed")
    rust = build_record("opencode", "defect-tg007", rust_run, "/stage")
    python_run = ReaderRun(argv=[])
    python_run.scan = ScanOutcome(
        sources=[
            {"key": "a", "revision": "r", "size_bytes": 1},
            {"key": "b", "revision": "r", "size_bytes": 1},
        ],
        complete=True,
    )
    empty = ReadOutcome(source_key="a", outcome="empty")
    empty.chat = {"id": "chat-empty", "title": None}
    full = ReadOutcome(source_key="b", outcome="complete")
    full.chat = {"id": "chat-full", "title": None}
    full.rows = [
        {
            "id": "m1",
            "context": {"kind": "root"},
            "role": "user",
            "content": "hi",
            "dialogue_text": None,
            "created_at": 1,
            "tools": {},
        },
        {
            "id": "m2",
            "context": {"kind": "parent", "id": "m1"},
            "role": "assistant",
            "content": "hello",
            "dialogue_text": None,
            "created_at": 2,
            "tools": {},
        },
    ]
    python_run.reads = [empty, full]
    python = build_record("opencode", "defect-tg007", python_run, "/stage")
    verdict = judge(rust, python)
    assert verdict.verdict == "PASS"
    assert verdict.diffs and all(
        diff.classification == "defect-fix" for diff in verdict.diffs
    )


def test_leakage_is_a_hard_failure() -> None:
    rust = _record("fixture", "hello")
    python = _record("fixture", "hiddenreasoning", content="hiddenreasoning")
    verdict = judge(rust, python)
    assert verdict.verdict == "FAIL"


def test_positional_ids_and_path_stripping() -> None:
    run = ReaderRun(argv=[])
    run.scan = ScanOutcome(
        sources=[{"key": "file:/stage/x.jsonl", "revision": "", "size_bytes": 1}],
        complete=True,
    )
    read = ReadOutcome(source_key="file:/stage/x.jsonl", outcome="complete")
    read.chat = {"id": "chat-1"}
    read.rows = [
        {
            "id": "uuid-1",
            "context": {"kind": "root"},
            "role": "user",
            "content": "hi",
            "dialogue_text": None,
            "created_at": 1,
            "tools": {},
        },
        {
            "id": "uuid-2",
            "context": {"kind": "parent", "id": "uuid-1"},
            "role": "assistant",
            "content": "hello",
            "dialogue_text": None,
            "created_at": 2,
            "tools": {},
        },
    ]
    run.reads = [read]
    record = build_record("claude", "fixture", run, "/stage")
    messages = record["chats"][0]["messages"]
    assert messages[0]["id"] == "#0"
    assert messages[1]["id"] == "#1"
    assert messages[1]["context"]["id"] == "#0"
    assert record["scan"]["sources"][0]["key"] == "file:<stage>/x.jsonl"

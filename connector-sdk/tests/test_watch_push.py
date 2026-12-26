"""Push watching: the hello advertisement, the serve-loop handler, the
stamp-poll watcher, and a host-shaped subscription over a real pipe."""

import json
import os
import queue
import struct
import subprocess
import sys
import threading
import time
from io import BytesIO
from pathlib import Path

import pytest

from mash.connector import serve
from mash.connector.watch import LockedWriter, Watcher, plain_roots, snapshot

PREFIX = struct.Struct("<I")
WAIT = 10.0


def input_frames(*requests):
    stream = BytesIO()
    for request in requests:
        value = json.dumps(request).encode()
        stream.write(PREFIX.pack(len(value)))
        stream.write(value)
    stream.seek(0)
    return stream


def frames(data: bytes):
    offset = 0
    while offset + PREFIX.size <= len(data):
        (size,) = PREFIX.unpack_from(data, offset)
        offset += PREFIX.size
        if offset + size > len(data):
            return
        yield json.loads(data[offset : offset + size])
        offset += size


def run(*requests, **options):
    output = BytesIO()
    serve(
        lambda roots: ([], True),
        lambda roots, source: (source, None),
        reader=input_frames(*requests),
        writer=output,
        **options,
    )
    return list(frames(output.getvalue()))


def eventually(predicate, timeout=WAIT):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return True
        time.sleep(0.01)
    return predicate()


def touch(path: Path, text: str) -> None:
    path.write_text(text)
    # Make the move visible even where mtime granularity is coarse.
    os.utime(path, ns=(time.time_ns(), time.time_ns() + 1_000_000_000))


# -- advertisement ----------------------------------------------------------


def test_hello_advertises_watch_push_by_default():
    hello = run({"type": "hello", "version": 1}, {"type": "stop"})[0]
    assert hello == {
        "type": "hello",
        "version": 1,
        "watch": False,
        "watch_push": True,
    }


def test_a_reader_can_opt_out_and_then_refuses_the_subscription(tmp_path):
    replies = run(
        {"type": "hello", "version": 1},
        {"type": "configure", "roots": [str(tmp_path)]},
        {"type": "watch_push"},
        {"type": "stop"},
        watch_push=False,
    )
    assert "watch_push" not in replies[0]
    assert replies[2] == {"type": "failed", "reason": "invalid_configuration"}


# -- handler ----------------------------------------------------------------


def test_watch_push_is_acknowledged_for_a_directory_root(tmp_path):
    replies = run(
        {"type": "hello", "version": 1},
        {"type": "configure", "roots": [str(tmp_path)]},
        {"type": "watch_push"},
        {"type": "watch_push"},
        {"type": "stop"},
        watch_interval=0.01,
    )
    # A repeated subscription is acknowledged without a second poll.
    assert replies[1:] == [
        {"type": "configured"},
        {"type": "watching"},
        {"type": "watching"},
    ]


def test_watch_push_before_configure_is_refused():
    replies = run(
        {"type": "hello", "version": 1},
        {"type": "watch_push"},
        {"type": "stop"},
    )
    # The host treats invalid_configuration as "could not attach a watch".
    assert replies[1] == {"type": "failed", "reason": "invalid_configuration"}


@pytest.mark.skipif(not hasattr(os, "mkfifo"), reason="needs FIFOs")
def test_watch_push_refuses_a_root_that_is_not_a_file_or_directory(tmp_path):
    fifo = tmp_path / "pipe"
    os.mkfifo(fifo)
    assert not plain_roots((fifo,))
    assert plain_roots((tmp_path, tmp_path / "missing"))
    replies = run(
        {"type": "hello", "version": 1},
        {"type": "configure", "roots": [str(fifo)]},
        {"type": "watch_push"},
        {"type": "stop"},
    )
    assert replies[2] == {"type": "failed", "reason": "invalid_configuration"}


# -- stamp poll -------------------------------------------------------------


def test_snapshot_moves_with_file_stamps(tmp_path):
    root = tmp_path / "history"
    absent = snapshot((root,))
    root.mkdir()
    (root / "nested").mkdir()
    session = root / "nested" / "a.jsonl"
    touch(session, "one\n")
    first = snapshot((root,))
    assert first != absent
    assert snapshot((root,)) == first
    touch(session, "one\ntwo\n")
    second = snapshot((root,))
    assert second != first
    (root / "b.jsonl").write_text("")
    third = snapshot((root,))
    assert set(third) - set(second) == {str(root / "b.jsonl")}
    session.unlink()
    assert str(session) not in snapshot((root,))


def test_watcher_emits_changed_when_a_stamp_moves(tmp_path):
    session = tmp_path / "a.jsonl"
    touch(session, "one\n")
    output = BytesIO()
    watcher = Watcher(LockedWriter(output), (tmp_path,), interval=0.01)
    watcher.start()
    try:
        time.sleep(0.1)
        assert output.getvalue() == b""  # nothing moved, nothing said
        touch(session, "one\ntwo\n")
        assert eventually(lambda: b"changed" in output.getvalue())
    finally:
        watcher.stop()
    replies = list(frames(output.getvalue()))
    assert replies and all(reply == {"type": "changed"} for reply in replies)


def test_watcher_follows_a_retarget_without_reporting_the_switch(tmp_path):
    first, second = tmp_path / "first", tmp_path / "second"
    first.mkdir()
    second.mkdir()
    (second / "x").write_text("x")
    output = BytesIO()
    watcher = Watcher(LockedWriter(output), (first,), interval=0.01)
    watcher.start()
    try:
        watcher.retarget((second,))
        time.sleep(0.1)
        assert output.getvalue() == b""
        touch(second / "x", "xy")
        assert eventually(lambda: b"changed" in output.getvalue())
    finally:
        watcher.stop()


def test_a_lost_watch_ends_the_subscription_with_watch_stopped(tmp_path):
    calls = []

    def observe(roots):
        calls.append(roots)
        if len(calls) > 1:
            raise PermissionError("root became unreadable")
        return {}

    output = BytesIO()
    watcher = Watcher(LockedWriter(output), (tmp_path,), interval=0.01, observe=observe)
    watcher.start()
    assert eventually(lambda: not watcher.alive)
    watcher.stop()
    assert list(frames(output.getvalue())) == [{"type": "watch_stopped"}]


# -- host-shaped integration ------------------------------------------------

CONNECTOR = """
import sys
from pathlib import Path

from mash.connector import serve
from mash.connectors.common import stamp_plain_file


def discover(roots):
    sources = []
    for root in roots:
        for path in sorted(root.glob("*.jsonl")):
            sources.append(stamp_plain_file(path).source(path.name))
    return sources, True


serve(discover, lambda roots, source: (source, None), watch_interval=0.05)
"""


class Host:
    """Speaks to a connector process the way the host's pool does."""

    def __init__(self) -> None:
        self.process = subprocess.Popen(
            [sys.executable, "-c", CONNECTOR],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
        )
        self.events: queue.Queue[dict | None] = queue.Queue()
        threading.Thread(target=self._relay, daemon=True).start()

    def _relay(self) -> None:
        stdout = self.process.stdout
        assert stdout is not None
        while prefix := stdout.read(PREFIX.size):
            (size,) = PREFIX.unpack(prefix)
            self.events.put(json.loads(stdout.read(size)))
        self.events.put(None)

    def send(self, request: dict) -> None:
        stdin = self.process.stdin
        assert stdin is not None
        value = json.dumps(request).encode()
        stdin.write(PREFIX.pack(len(value)) + value)
        stdin.flush()

    def receive(self) -> dict | None:
        return self.events.get(timeout=WAIT)

    def until(self, kind: str) -> tuple[dict, list[dict]]:
        """The next event of a kind, and the `changed` events seen on the way."""

        changes: list[dict] = []
        while (event := self.receive()) is not None:
            if event["type"] == kind:
                return event, changes
            if event["type"] == "changed":
                changes.append(event)
        raise AssertionError(f"connector closed before {kind}")

    def scan(self, request_id: int) -> tuple[list[dict], list[dict]]:
        self.send({"type": "scan", "request_id": request_id})
        sources: list[dict] = []
        changes: list[dict] = []
        while (event := self.receive()) is not None:
            if event["type"] == "changed":
                changes.append(event)
            elif event["type"] == "source":
                sources.append(event["source"])
            elif event["type"] == "scan_finished":
                assert event == {
                    "type": "scan_finished",
                    "request_id": request_id,
                    "complete": True,
                }
                return sources, changes
        raise AssertionError("connector closed during a scan")


def test_a_subscribed_host_hears_changed_when_a_root_file_moves(tmp_path):
    session = tmp_path / "a.jsonl"
    session.write_text('{"n": 1}\n')
    host = Host()
    try:
        host.send({"type": "hello", "version": 1})
        hello = host.receive()
        assert hello is not None and hello["watch_push"] is True
        host.send(
            {"type": "configure", "roots": [str(tmp_path)], "authoritative": True}
        )
        assert host.receive() == {"type": "configured"}
        host.send({"type": "watch_push"})
        assert host.receive() == {"type": "watching"}

        before, _ = host.scan(1)
        assert [source["key"] for source in before] == ["a.jsonl"]

        with session.open("a") as stream:
            stream.write('{"n": 2}\n')
        changed, _ = host.until("changed")
        assert changed == {"type": "changed"}

        # The host reconciles with a scan; replies still arrive in order
        # around any further notifications on the same pipe.
        after, _ = host.scan(2)
        assert after[0]["size_bytes"] > before[0]["size_bytes"]

        (tmp_path / "b.jsonl").write_text("")
        host.until("changed")
        added, _ = host.scan(3)
        assert [source["key"] for source in added] == ["a.jsonl", "b.jsonl"]

        host.send({"type": "stop"})
        assert host.process.wait(timeout=WAIT) == 0
    finally:
        if host.process.poll() is None:
            host.process.kill()
            host.process.wait()

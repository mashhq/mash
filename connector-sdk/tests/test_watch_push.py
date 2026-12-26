"""Push watch: the hello advertisement, the watch_push handler, the stamp poll.

The wire shapes are the host's (``crates/mash-ingest/src/connector.rs``):
``watch_push`` is acknowledged with ``watching``, then ``changed`` events
share the pipe with scan and read replies, and ``watch_stopped`` ends a
subscription the reader cannot keep.
"""

import json
import os
import struct
import subprocess
import sys
import textwrap
import threading
import time
from io import BytesIO
from pathlib import Path

import pytest

from mash.connector import Source, serve
from mash.connector import watch as watch_module
from mash.connector.watch import StampWatch, WatchRefused, plain_roots, snapshot

PREFIX = struct.Struct("<I")
FAST = 0.02


def frame(request: dict) -> bytes:
    value = json.dumps(request).encode()
    return PREFIX.pack(len(value)) + value


def frames(*requests: dict) -> BytesIO:
    return BytesIO(b"".join(frame(request) for request in requests))


def events(stream: BytesIO) -> list[dict]:
    stream.seek(0)
    found = []
    while prefix := stream.read(PREFIX.size):
        (size,) = PREFIX.unpack(prefix)
        found.append(json.loads(stream.read(size)))
    return found


def read_event(stream) -> dict:
    prefix = stream.read(PREFIX.size)
    assert len(prefix) == PREFIX.size, "connector closed its output"
    (size,) = PREFIX.unpack(prefix)
    return json.loads(stream.read(size))


def no_sources(roots):
    return [], True


def no_read(roots, source):
    return source, None


def bump(path: Path, text: str) -> None:
    """Rewrite a file so its stamp moves even on a coarse-mtime filesystem."""

    before = path.stat() if path.exists() else None
    path.write_text(text)
    if before is not None and path.stat().st_mtime_ns == before.st_mtime_ns:
        os.utime(path, ns=(before.st_atime_ns, before.st_mtime_ns + 1_000_000))


# -- advertisement ----------------------------------------------------------


def test_hello_advertises_watch_push_by_default():
    output = BytesIO()
    serve(
        no_sources,
        no_read,
        reader=frames({"type": "hello", "version": 1}),
        writer=output,
    )
    assert events(output) == [
        {"type": "hello", "version": 1, "watch": False, "watch_push": True}
    ]


def test_a_reader_without_filesystem_roots_can_opt_out(tmp_path):
    output = BytesIO()
    serve(
        no_sources,
        no_read,
        reader=frames(
            {"type": "hello", "version": 1},
            {"type": "configure", "roots": [str(tmp_path)]},
            {"type": "watch_push"},
            {"type": "stop"},
        ),
        writer=output,
        watch_push=False,
    )
    hello, configured, refused = events(output)
    assert hello == {"type": "hello", "version": 1, "watch": False}
    assert configured == {"type": "configured"}
    assert refused == {"type": "failed", "reason": "invalid_configuration"}


# -- handler ----------------------------------------------------------------


def test_watch_push_before_configure_is_refused_not_fatal():
    output = BytesIO()
    serve(
        no_sources,
        no_read,
        reader=frames(
            {"type": "hello", "version": 1},
            {"type": "watch_push"},
            {"type": "configure", "roots": []},
            {"type": "scan", "request_id": 1},
            {"type": "stop"},
        ),
        writer=output,
    )
    replies = events(output)[1:]
    assert replies == [
        {"type": "failed", "reason": "invalid_configuration"},
        {"type": "configured"},
        {"type": "scan_finished", "request_id": 1, "complete": True},
    ]


@pytest.mark.skipif(not hasattr(os, "mkfifo"), reason="needs FIFOs")
def test_a_root_that_is_not_a_plain_file_or_directory_is_refused(tmp_path):
    fifo = tmp_path / "pipe"
    os.mkfifo(fifo)
    output = BytesIO()
    serve(
        no_sources,
        no_read,
        reader=frames(
            {"type": "hello", "version": 1},
            {"type": "configure", "roots": [str(tmp_path), str(fifo)]},
            {"type": "watch_push"},
            {"type": "stop"},
        ),
        writer=output,
    )
    assert events(output)[2] == {
        "type": "failed",
        "reason": "invalid_configuration",
    }


def test_watch_push_is_acknowledged_and_stop_ends_the_poll(tmp_path):
    (tmp_path / "a.jsonl").write_text("{}\n")
    output = BytesIO()
    before = {thread.ident for thread in threading.enumerate()}
    serve(
        no_sources,
        no_read,
        reader=frames(
            {"type": "hello", "version": 1},
            {"type": "configure", "roots": [str(tmp_path)]},
            {"type": "watch_push"},
            {"type": "watch_push"},
            {"type": "stop"},
        ),
        writer=output,
        watch_interval=FAST,
    )
    replies = events(output)[1:]
    # A repeated subscription is acknowledged again, not doubled.
    assert replies == [
        {"type": "configured"},
        {"type": "watching"},
        {"type": "watching"},
    ]
    leftover = [
        thread
        for thread in threading.enumerate()
        if thread.name == "mash-connector-watch" and thread.ident not in before
    ]
    assert not any(thread.is_alive() for thread in leftover)
    # Nothing is written after serve returns, however long the poll had.
    length = len(output.getvalue())
    bump(tmp_path / "a.jsonl", "{}\n{}\n")
    time.sleep(FAST * 5)
    assert len(output.getvalue()) == length


class _Session:
    """serve() on real pipes in a thread, so requests and events interleave."""

    def __init__(self, root: Path, discover=no_sources) -> None:
        host_read, connector_write = os.pipe()
        connector_read, host_write = os.pipe()
        self._requests = os.fdopen(host_write, "wb", buffering=0)
        self.replies = os.fdopen(host_read, "rb")
        connector_in = os.fdopen(connector_read, "rb")
        connector_out = os.fdopen(connector_write, "wb")

        def run() -> None:
            try:
                serve(
                    discover,
                    no_read,
                    reader=connector_in,
                    writer=connector_out,
                    watch_interval=FAST,
                )
            finally:
                connector_out.close()
                connector_in.close()

        self._thread = threading.Thread(target=run, daemon=True)
        self._thread.start()
        self.send({"type": "hello", "version": 1})
        assert read_event(self.replies)["watch_push"] is True
        self.send({"type": "configure", "roots": [str(root)]})
        assert read_event(self.replies) == {"type": "configured"}

    def send(self, request: dict) -> None:
        self._requests.write(frame(request))

    def close(self) -> None:
        self.send({"type": "stop"})
        self._requests.close()
        self._thread.join(timeout=5)
        assert not self._thread.is_alive()
        self.replies.close()


def test_changed_follows_a_moved_stamp_and_shares_the_pipe_with_replies(tmp_path):
    history = tmp_path / "history.jsonl"
    history.write_text("{}\n")
    source = Source(key="history", revision="r1")
    session = _Session(tmp_path, discover=lambda roots: ([source], True))
    try:
        session.send({"type": "watch_push"})
        assert read_event(session.replies) == {"type": "watching"}
        bump(history, "{}\n{}\n")
        assert read_event(session.replies) == {"type": "changed"}
        # Scan replies still arrive whole, with or without a change between.
        session.send({"type": "scan", "request_id": 1})
        (tmp_path / "new.jsonl").write_text("{}\n")
        seen = []
        while not any(event["type"] == "scan_finished" for event in seen):
            seen.append(read_event(session.replies))
        scan = [event for event in seen if event["type"] != "changed"]
        assert scan == [
            {"type": "source", "request_id": 1, "source": source.model_dump()},
            {"type": "scan_finished", "request_id": 1, "complete": True},
        ]
        if not any(event["type"] == "changed" for event in seen):
            assert read_event(session.replies) == {"type": "changed"}
    finally:
        session.close()


def test_reconfiguring_away_from_plain_roots_stops_the_watch(tmp_path):
    if not hasattr(os, "mkfifo"):
        pytest.skip("needs FIFOs")
    fifo = tmp_path / "pipe"
    session = _Session(tmp_path)
    try:
        session.send({"type": "watch_push"})
        assert read_event(session.replies) == {"type": "watching"}
        os.mkfifo(fifo)
        # Let the poll settle on the FIFO's appearance before reconfiguring.
        assert read_event(session.replies) == {"type": "changed"}
        session.send({"type": "configure", "roots": [str(fifo)]})
        assert read_event(session.replies) == {"type": "configured"}
        assert read_event(session.replies) == {"type": "watch_stopped"}
    finally:
        session.close()


# -- stamp poll -------------------------------------------------------------


def test_snapshot_stamps_files_under_directory_and_file_roots(tmp_path):
    tree = tmp_path / "tree"
    (tree / "nested").mkdir(parents=True)
    (tree / "nested" / "b.jsonl").write_text("b")
    (tree / "a.jsonl").write_text("a")
    store = tmp_path / "state.vscdb"
    store.write_text("db")
    missing = tmp_path / "later"
    stamps = snapshot((tree, store, missing))
    assert set(stamps) == {
        str(tree / "a.jsonl"),
        str(tree / "nested" / "b.jsonl"),
        str(store),
        str(missing),
    }
    assert stamps[str(missing)] is None
    stamped = stamps[str(tree / "a.jsonl")]
    assert stamped is not None and stamped.size_bytes == 1
    # A file root is a session store: its WAL sidecar moves its stamp.
    Path(f"{store}-wal").write_text("wal")
    assert snapshot((store,))[str(store)] != stamps[str(store)]


def test_poll_emits_changed_only_when_a_stamp_moves(tmp_path):
    history = tmp_path / "a.jsonl"
    history.write_text("one\n")
    emitted: list[str] = []

    def emit(kind: str) -> bool:
        emitted.append(kind)
        return True

    watch = StampWatch((tmp_path,), emit, interval=FAST)
    assert watch.poll() and emitted == []
    bump(history, "one\ntwo\n")
    assert watch.poll() and emitted == ["changed"]
    assert watch.poll() and emitted == ["changed"]
    (tmp_path / "b.jsonl").write_text("new\n")
    watch.poll()
    history.unlink()
    watch.poll()
    assert emitted == ["changed"] * 3


def test_a_missing_root_is_watchable_and_its_appearance_is_a_change(tmp_path):
    root = tmp_path / "later"
    assert plain_roots((root,))
    emitted: list[str] = []
    watch = StampWatch((root,), lambda kind: emitted.append(kind) or True)
    root.mkdir()
    (root / "a.jsonl").write_text("{}\n")
    watch.poll()
    assert emitted == ["changed"]


@pytest.mark.skipif(not hasattr(os, "mkfifo"), reason="needs FIFOs")
def test_stamp_watch_refuses_special_files(tmp_path):
    fifo = tmp_path / "pipe"
    os.mkfifo(fifo)
    assert not plain_roots((fifo,))
    with pytest.raises(WatchRefused):
        StampWatch((fifo,), lambda kind: True)


def test_retarget_rebaselines_on_the_new_roots(tmp_path):
    first = tmp_path / "first"
    second = tmp_path / "second"
    first.mkdir()
    second.mkdir()
    (second / "a.jsonl").write_text("{}\n")
    emitted: list[str] = []
    watch = StampWatch((first,), lambda kind: emitted.append(kind) or True)
    watch.retarget((second,))
    assert watch.poll() and emitted == []
    bump(second / "a.jsonl", "{}\n{}\n")
    watch.poll()
    assert emitted == ["changed"]


def test_a_broken_poll_ends_the_subscription_with_watch_stopped(tmp_path, monkeypatch):
    emitted: list[str] = []
    done = threading.Event()

    def emit(kind: str) -> bool:
        emitted.append(kind)
        done.set()
        return True

    watch = StampWatch((tmp_path,), emit, interval=FAST)

    def broken(roots):
        raise RuntimeError("stamp failed")

    monkeypatch.setattr(watch_module, "snapshot", broken)
    watch.start()
    assert done.wait(5)
    watch.stop()
    assert emitted == ["watch_stopped"]


def test_a_closed_emitter_ends_the_poll(tmp_path):
    history = tmp_path / "a.jsonl"
    history.write_text("{}\n")
    watch = StampWatch((tmp_path,), lambda kind: False, interval=FAST)
    watch.start()
    bump(history, "{}\n{}\n")
    deadline = time.monotonic() + 5
    while watch._thread.is_alive() and time.monotonic() < deadline:
        time.sleep(FAST)
    assert not watch._thread.is_alive()


# -- integration: the host's pool-test shape --------------------------------

READER = textwrap.dedent(
    """
    import sys
    from pathlib import Path

    from mash.connector import Source, serve
    from mash.connectors.common import stamp_plain_file


    def discover(roots):
        sources = []
        for root in roots:
            for path in sorted(root.rglob("*.jsonl")):
                stamp = stamp_plain_file(path)
                sources.append(stamp.source(path.name))
        return sources, True


    def read(roots, source):
        return source, None


    serve(discover, read, watch_interval=float(sys.argv[1]))
    """
)


def test_a_subscribed_reader_process_pushes_changed_for_a_file_under_its_root(
    tmp_path,
):
    """Hello, Configured, Watching, Changed, ScanFinished, as pool.rs expects."""

    root = tmp_path / "history"
    root.mkdir()
    history = root / "session.jsonl"
    history.write_text('{"turn": 1}\n')
    process = subprocess.Popen(
        [sys.executable, "-c", READER, str(FAST)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    )
    assert process.stdin is not None and process.stdout is not None
    stdin = process.stdin
    stdout = process.stdout

    def send(request: dict) -> None:
        stdin.write(frame(request))
        stdin.flush()

    try:
        send({"type": "hello", "version": 1})
        assert read_event(stdout)["watch_push"] is True
        send({"type": "configure", "roots": [str(root)], "authoritative": True})
        assert read_event(stdout) == {"type": "configured"}
        send({"type": "watch_push"})
        assert read_event(stdout) == {"type": "watching"}

        bump(history, '{"turn": 1}\n{"turn": 2}\n')
        assert read_event(stdout) == {"type": "changed"}

        send({"type": "scan", "request_id": 1})
        replies = []
        while not replies or replies[-1]["type"] != "scan_finished":
            event = read_event(stdout)
            if event["type"] != "changed":
                replies.append(event)
        assert replies[0]["type"] == "source"
        assert replies[0]["source"]["key"] == "session.jsonl"
        assert replies[0]["source"]["size_bytes"] == history.stat().st_size
        assert replies[-1] == {
            "type": "scan_finished",
            "request_id": 1,
            "complete": True,
        }
        send({"type": "stop"})
        stdin.close()
        assert process.wait(timeout=10) == 0
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()

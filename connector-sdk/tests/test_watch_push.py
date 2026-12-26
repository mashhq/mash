"""Push watching: the hello advertisement, the handler and a live subscription."""

import json
import os
import queue
import struct
import subprocess
import sys
import threading
from io import BytesIO

import pytest

from mash.connector import Source, serve
from mash.connector.watch import watchable

PREFIX = struct.Struct("<I")
TIMEOUT = 10.0


def frame(request):
    value = json.dumps(request).encode()
    return PREFIX.pack(len(value)) + value


def input_frames(*requests):
    return BytesIO(b"".join(frame(request) for request in requests))


def events(stream):
    stream.seek(0)
    while prefix := stream.read(PREFIX.size):
        (size,) = PREFIX.unpack(prefix)
        yield json.loads(stream.read(size))


def read_exact(stream, size):
    data = b""
    while len(data) < size:
        part = stream.read(size - len(data))
        if not part:
            return None
        data += part
    return data


class Pipe:
    """The host's end of a connector pipe: framed writes, queued replies."""

    def __init__(self, to_connector, from_connector):
        self._to = to_connector
        self._replies = queue.Queue()
        self._pump = threading.Thread(
            target=self._read, args=(from_connector,), daemon=True
        )
        self._pump.start()

    def _read(self, stream):
        while (prefix := read_exact(stream, PREFIX.size)) is not None:
            (size,) = PREFIX.unpack(prefix)
            payload = read_exact(stream, size)
            if payload is None:
                break
            self._replies.put(json.loads(payload))
        self._replies.put(None)

    def send(self, request):
        self._to.write(frame(request))
        self._to.flush()

    def receive(self, timeout=TIMEOUT):
        return self._replies.get(timeout=timeout)

    def reply(self, timeout=TIMEOUT):
        """The next request reply, skipping watch notifications like the relay."""

        while True:
            event = self.receive(timeout)
            if event is None or event["type"] not in ("changed", "watch_stopped"):
                return event

    def handshake(self, roots):
        self.send({"type": "hello", "version": 1})
        hello = self.receive()
        self.send({"type": "configure", "roots": [str(root) for root in roots]})
        assert self.receive() == {"type": "configured"}
        return hello


class InProcess(Pipe):
    """``serve`` on a thread over real OS pipes, polling every 10 ms."""

    def __init__(self, discover, **options):
        serve_in, host_out = os.pipe()
        host_in, serve_out = os.pipe()
        reader = os.fdopen(serve_in, "rb", buffering=0)
        writer = os.fdopen(serve_out, "wb")

        def run():
            try:
                serve(
                    discover,
                    lambda roots, source: (source, None),
                    reader=reader,
                    writer=writer,
                    watch_interval=0.01,
                    **options,
                )
            finally:
                writer.close()
                reader.close()

        self._serving = threading.Thread(target=run, daemon=True)
        self._serving.start()
        super().__init__(
            os.fdopen(host_out, "wb", buffering=0),
            os.fdopen(host_in, "rb", buffering=0),
        )

    def close(self):
        self.send({"type": "stop"})
        self._serving.join(TIMEOUT)
        assert not self._serving.is_alive()


class Stamps:
    """A discovery callback whose one source revision the test moves."""

    def __init__(self):
        self.revision = "rev-1"
        self.failing = False
        self.polled = threading.Event()

    def __call__(self, roots):
        # Signal only once this poll's answer is fixed, so a test that moves
        # the stamp after `wait_for_poll` never moves the baseline itself.
        try:
            if self.failing:
                raise OSError("history unreadable")
            return [Source(key="chat", revision=self.revision)], True
        finally:
            self.polled.set()

    def wait_for_poll(self):
        self.polled.clear()
        assert self.polled.wait(TIMEOUT)


def test_hello_advertises_watch_push_by_default():
    output = BytesIO()
    serve(
        lambda roots: ([], True),
        lambda roots, source: (source, None),
        reader=input_frames({"type": "hello", "version": 1}, {"type": "stop"}),
        writer=output,
    )
    assert list(events(output)) == [
        {"type": "hello", "version": 1, "watch": False, "watch_push": True}
    ]


def test_a_reader_can_opt_out_of_watch_push(tmp_path):
    output = BytesIO()
    serve(
        lambda roots: ([], True),
        lambda roots, source: (source, None),
        reader=input_frames(
            {"type": "hello", "version": 1},
            {"type": "configure", "roots": [str(tmp_path)]},
            {"type": "watch_push"},
            {"type": "stop"},
        ),
        writer=output,
        watch_push=False,
    )
    hello, configured, refused = events(output)
    assert "watch_push" not in hello
    assert configured == {"type": "configured"}
    assert refused == {"type": "failed", "reason": "invalid_configuration"}


def test_watch_push_before_configure_is_refused():
    output = BytesIO()
    serve(
        lambda roots: ([], True),
        lambda roots, source: (source, None),
        reader=input_frames(
            {"type": "hello", "version": 1},
            {"type": "watch_push"},
            {"type": "stop"},
        ),
        writer=output,
    )
    assert list(events(output))[1:] == [
        {"type": "failed", "reason": "invalid_configuration"}
    ]


@pytest.mark.skipif(not hasattr(os, "mkfifo"), reason="needs a FIFO")
def test_watch_push_refuses_a_root_that_is_not_a_file_or_directory(tmp_path):
    fifo = tmp_path / "fifo"
    os.mkfifo(fifo)
    output = BytesIO()
    serve(
        lambda roots: ([], True),
        lambda roots, source: (source, None),
        reader=input_frames(
            {"type": "hello", "version": 1},
            {"type": "configure", "roots": [str(tmp_path), str(fifo)]},
            {"type": "watch_push"},
            {"type": "stop"},
        ),
        writer=output,
    )
    assert list(events(output))[2:] == [
        {"type": "failed", "reason": "invalid_configuration"}
    ]


def test_plain_files_directories_and_missing_roots_are_watchable(tmp_path):
    history = tmp_path / "history.jsonl"
    history.write_text("{}\n")
    assert watchable((tmp_path, history, tmp_path / "not-yet"))
    assert watchable(())
    if hasattr(os, "mkfifo"):
        os.mkfifo(tmp_path / "fifo")
        assert not watchable((tmp_path, tmp_path / "fifo"))


def test_a_moved_source_stamp_pushes_changed(tmp_path):
    stamps = Stamps()
    host = InProcess(stamps)
    assert host.handshake([tmp_path])["watch_push"] is True
    host.send({"type": "watch_push"})
    assert host.receive() == {"type": "watching"}
    stamps.wait_for_poll()
    stamps.revision = "rev-2"
    assert host.receive() == {"type": "changed"}
    # A second subscription request while watching is acknowledged again.
    host.send({"type": "watch_push"})
    assert host.reply() == {"type": "watching"}
    host.close()


def test_unmoved_stamps_push_nothing_between_replies(tmp_path):
    stamps = Stamps()
    host = InProcess(stamps)
    host.handshake([tmp_path])
    host.send({"type": "watch_push"})
    assert host.receive() == {"type": "watching"}
    for _ in range(5):
        stamps.wait_for_poll()
    host.send({"type": "scan", "request_id": 1})
    assert host.receive()["type"] == "source"
    assert host.receive() == {
        "type": "scan_finished",
        "request_id": 1,
        "complete": True,
    }
    host.close()


def test_a_failing_poll_stops_the_watch_but_not_the_connector(tmp_path):
    stamps = Stamps()
    host = InProcess(stamps)
    host.handshake([tmp_path])
    host.send({"type": "watch_push"})
    assert host.receive() == {"type": "watching"}
    stamps.wait_for_poll()
    stamps.failing = True
    assert host.receive() == {"type": "watch_stopped"}
    host.send({"type": "scan", "request_id": 1})
    assert host.receive() == {
        "type": "failed",
        "request_id": 1,
        "reason": "read_failed",
    }
    # The ended subscription can be taken again once discovery recovers.
    stamps.failing = False
    host.send({"type": "watch_push"})
    assert host.receive() == {"type": "watching"}
    stamps.wait_for_poll()
    stamps.revision = "rev-2"
    assert host.receive() == {"type": "changed"}
    host.close()


def test_a_failing_baseline_stops_the_watch(tmp_path):
    stamps = Stamps()
    stamps.failing = True
    host = InProcess(stamps)
    host.handshake([tmp_path])
    host.send({"type": "watch_push"})
    assert host.receive() == {"type": "watching"}
    assert host.receive() == {"type": "watch_stopped"}
    host.close()


CONNECTOR = """
from mash.connector import serve
from mash.connectors.common import stamp_plain_file


def discover(roots):
    sources = []
    for root in roots:
        for path in sorted(root.rglob("*.jsonl")):
            key = path.relative_to(root).as_posix()
            sources.append(stamp_plain_file(path).source(key))
    return sources, True


serve(discover, lambda roots, source: (source, None), watch_interval=0.05)
"""


def test_a_subscribed_connector_pushes_changed_for_an_edited_file(tmp_path):
    """The host pool's shape: start, subscribe, scan, edit, see `changed`."""

    script = tmp_path / "reader.py"
    script.write_text(CONNECTOR)
    history = tmp_path / "history"
    (history / "project").mkdir(parents=True)
    session = history / "project" / "session.jsonl"
    session.write_text('{"type":"user"}\n')
    process = subprocess.Popen(
        [sys.executable, str(script)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    )
    try:
        assert process.stdin is not None
        assert process.stdout is not None
        host = Pipe(process.stdin, process.stdout)
        assert host.handshake([history])["watch_push"] is True
        host.send({"type": "watch_push"})
        assert host.receive() == {"type": "watching"}
        host.send({"type": "scan", "request_id": 1})
        first = host.reply()
        assert first["type"] == "source"
        assert first["source"]["key"] == "project/session.jsonl"
        assert host.reply()["type"] == "scan_finished"

        changed = None
        for _ in range(100):
            with session.open("a") as stream:
                stream.write('{"type":"assistant"}\n')
            try:
                changed = host.receive(timeout=0.2)
            except queue.Empty:
                continue
            break
        assert changed == {"type": "changed"}

        host.send({"type": "scan", "request_id": 2})
        rescanned = host.reply()
        assert rescanned["source"]["key"] == "project/session.jsonl"
        assert rescanned["source"]["size_bytes"] > first["source"]["size_bytes"]
        assert host.reply() == {
            "type": "scan_finished",
            "request_id": 2,
            "complete": True,
        }
        host.send({"type": "stop"})
        assert process.wait(TIMEOUT) == 0
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()


"""Push watching: the hello advertisement, the handler, and a live subscription."""

import json
import os
import queue
import struct
import threading
from io import BytesIO
from pathlib import Path

import pytest

from mash.connector import Source, serve
from mash.connector.watch import PushWatch, plain_roots, snapshot

PREFIX = struct.Struct("<I")
FAST = 0.02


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


def run(*requests, **options):
    output = BytesIO()
    serve(
        lambda roots: ([], True),
        lambda roots, accepted: (accepted, None),
        reader=input_frames(*requests),
        writer=output,
        **options,
    )
    return list(events(output))


HELLO = {"type": "hello", "version": 1}


def configure(*roots):
    return {"type": "configure", "roots": [str(root) for root in roots]}


def test_hello_advertises_push_watching_by_default():
    assert run(HELLO)[0] == {
        "type": "hello",
        "version": 1,
        "watch": False,
        "watch_push": True,
    }


def test_a_reader_can_opt_out_and_is_refused_a_subscription(tmp_path):
    replies = run(HELLO, configure(tmp_path), {"type": "watch_push"}, watch_push=False)
    assert "watch_push" not in replies[0]
    assert replies[2] == {"type": "failed", "reason": "invalid_configuration"}


def test_subscribing_before_configure_is_refused():
    replies = run(HELLO, {"type": "watch_push"})
    assert replies[1] == {"type": "failed", "reason": "invalid_configuration"}


@pytest.mark.skipif(not hasattr(os, "mkfifo"), reason="needs a FIFO")
def test_a_root_that_is_not_a_plain_file_or_directory_is_refused(tmp_path):
    fifo = tmp_path / "pipe"
    os.mkfifo(fifo)
    replies = run(
        HELLO,
        configure(tmp_path, fifo),
        {"type": "watch_push"},
        {"type": "scan", "request_id": 1},
    )
    # The host treats this refusal as "no watch" and keeps serving.
    assert replies[2] == {"type": "failed", "reason": "invalid_configuration"}
    assert replies[3] == {"type": "scan_finished", "request_id": 1, "complete": True}


def test_plain_roots_subscribe_and_stop_ends_the_watch(tmp_path):
    (tmp_path / "chat.jsonl").write_text("{}\n")
    before = threading.active_count()
    replies = run(
        HELLO,
        configure(tmp_path, tmp_path / "chat.jsonl", tmp_path / "not-yet"),
        {"type": "watch_push"},
        {"type": "watch_push"},
        {"type": "stop"},
    )
    assert replies[1:] == [
        {"type": "configured"},
        {"type": "watching"},
        {"type": "watching"},
    ]
    assert threading.active_count() == before


def test_plain_roots_accept_files_directories_and_missing_paths(tmp_path):
    (tmp_path / "file").write_text("x")
    assert plain_roots([tmp_path, tmp_path / "file", tmp_path / "missing"])


def test_snapshot_stamps_every_file_under_the_roots(tmp_path):
    (tmp_path / "nested").mkdir()
    (tmp_path / "nested" / "store.db-wal").write_bytes(b"12345")
    (tmp_path / "top.jsonl").write_bytes(b"1")
    stamps = snapshot((tmp_path,))
    assert {Path(path).name: size for path, (size, _) in stamps.items()} == {
        "store.db-wal": 5,
        "top.jsonl": 1,
    }


class Recorder:
    def __init__(self):
        self.events = queue.Queue()

    def __call__(self, event):
        self.events.put(event)

    def next(self, timeout=5):
        return self.events.get(timeout=timeout)

    def quiet(self, wait=FAST * 10):
        with pytest.raises(queue.Empty):
            self.events.get(timeout=wait)


def test_handler_pushes_changed_when_a_stamp_moves(tmp_path):
    chat = tmp_path / "chat.jsonl"
    chat.write_text("{}\n")
    sent = Recorder()
    watch = PushWatch((tmp_path,), sent, interval=FAST)
    watch.start()
    try:
        sent.quiet()
        with chat.open("a") as handle:
            handle.write("{}\n")
        assert sent.next() == {"type": "changed"}
        sent.quiet()
        (tmp_path / "new.jsonl").write_text("{}\n")
        assert sent.next() == {"type": "changed"}
        chat.unlink()
        assert sent.next() == {"type": "changed"}
    finally:
        watch.stop()
    (tmp_path / "after-stop.jsonl").write_text("{}\n")
    sent.quiet()


def test_handler_follows_reconfigured_roots(tmp_path):
    first = tmp_path / "first"
    second = tmp_path / "second"
    first.mkdir()
    second.mkdir()
    sent = Recorder()
    watch = PushWatch((first,), sent, interval=FAST)
    watch.start()
    try:
        watch.retarget((second,))
        sent.quiet()
        (second / "chat.jsonl").write_text("{}\n")
        assert sent.next() == {"type": "changed"}
    finally:
        watch.stop()


@pytest.mark.skipif(not hasattr(os, "mkfifo"), reason="needs a FIFO")
def test_handler_ends_the_subscription_when_a_root_stops_being_plain(tmp_path):
    root = tmp_path / "history.jsonl"
    root.write_text("{}\n")
    sent = Recorder()
    watch = PushWatch((root,), sent, interval=FAST)
    watch.start()
    try:
        root.unlink()
        os.mkfifo(root)
        assert sent.next() == {"type": "watch_stopped"}
        sent.quiet()
    finally:
        watch.stop()


def test_handler_exits_quietly_when_the_host_has_gone(tmp_path):
    calls = []

    def closed(event):
        calls.append(event)
        raise BrokenPipeError

    watch = PushWatch((tmp_path,), closed, interval=FAST)
    watch.start()
    (tmp_path / "chat.jsonl").write_text("{}\n")
    watch._thread.join(timeout=5)
    assert not watch._thread.is_alive()
    assert calls == [{"type": "changed"}]


def read_exact(stream, size):
    data = b""
    while len(data) < size and (part := stream.read(size - len(data))):
        data += part
    return data


class Host:
    """The host side of a live connector pipe, shaped like the pool test.

    A relay thread reads every frame the connector writes, as
    ``connectors/output.rs`` does once subscribed.
    """

    def __init__(self, discover):
        to_connector, requests = os.pipe()
        self._replies, from_connector = os.pipe()
        self.frames = queue.Queue()
        self._out = os.fdopen(requests, "wb", buffering=0)

        def connector():
            # The connector process: its pipes close when serve returns.
            with (
                os.fdopen(to_connector, "rb") as reader,
                os.fdopen(from_connector, "wb") as writer,
            ):
                serve(
                    discover,
                    lambda roots, accepted: (accepted, None),
                    reader=reader,
                    writer=writer,
                    watch_interval=FAST,
                )

        self._connector = threading.Thread(target=connector, daemon=True)
        self._relay = threading.Thread(target=self._relay_frames, daemon=True)
        self._connector.start()
        self._relay.start()

    def _relay_frames(self):
        with os.fdopen(self._replies, "rb", buffering=0) as stream:
            while len(prefix := read_exact(stream, PREFIX.size)) == PREFIX.size:
                (size,) = PREFIX.unpack(prefix)
                self.frames.put(json.loads(read_exact(stream, size)))

    def send(self, request):
        self._out.write(frame(request))

    def receive(self):
        return self.frames.get(timeout=5)

    def close(self):
        self.send({"type": "stop"})
        self._out.close()
        self._connector.join(timeout=5)
        self._relay.join(timeout=5)
        assert not self._connector.is_alive()


def test_a_subscribed_connector_pushes_changed_between_replies(tmp_path):
    chat = tmp_path / "project" / "chat.jsonl"
    chat.parent.mkdir()
    chat.write_text("{}\n")
    source = Source(key="chat", revision="rev-1")
    host = Host(lambda roots: ([source], True))
    try:
        host.send(HELLO)
        assert host.receive()["watch_push"] is True
        host.send(configure(tmp_path))
        assert host.receive() == {"type": "configured"}
        host.send({"type": "watch_push"})
        assert host.receive() == {"type": "watching"}

        with chat.open("a") as handle:
            handle.write('{"type": "user"}\n')
        assert host.receive() == {"type": "changed"}

        # The subscription does not take the pipe away from requests: a scan
        # after the change is answered, with any further `changed` frames
        # free to land between its replies.
        host.send({"type": "scan", "request_id": 1})
        replies = []
        while not replies or replies[-1]["type"] != "scan_finished":
            reply = host.receive()
            if reply["type"] != "changed":
                replies.append(reply)
        assert replies == [
            {"type": "source", "request_id": 1, "source": source.model_dump()},
            {"type": "scan_finished", "request_id": 1, "complete": True},
        ]

        (tmp_path / "project" / "second.jsonl").write_text("{}\n")
        assert host.receive() == {"type": "changed"}
    finally:
        host.close()

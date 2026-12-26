import json
import struct
from io import BytesIO
from pathlib import Path

import pytest

from mash.connector import (
    Chat,
    InvalidChat,
    Message,
    ReadDiagnostics,
    Source,
    serve,
)

PREFIX = struct.Struct("<I")


def input_frames(*requests):
    stream = BytesIO()
    for request in requests:
        value = json.dumps(request).encode()
        stream.write(PREFIX.pack(len(value)))
        stream.write(value)
    stream.seek(0)
    return stream


def events(stream):
    stream.seek(0)
    while prefix := stream.read(PREFIX.size):
        (size,) = PREFIX.unpack(prefix)
        yield json.loads(stream.read(size))


def test_source_and_messages_travel_over_the_pipe_in_order():
    source = Source(key="chat", revision="rev-1")
    chat = Chat(
        id="chat",
        messages=[
            Message(id="first", role="user", text="Hello"),
            Message(id="reply", role="assistant", text="Hi", parent="first"),
        ],
    )
    reader = input_frames(
        {"type": "hello", "version": 1},
        {"type": "configure", "roots": ["history"]},
        {"type": "scan", "request_id": 1},
        {"type": "read", "request_id": 2, "source": source.model_dump()},
        {"type": "stop"},
    )
    output = BytesIO()
    serve(
        lambda roots: ([source], True),
        lambda roots, accepted: (accepted, chat),
        reader=reader,
        writer=output,
    )
    handshake, configured, discovered, scan, metadata, messages, finished = events(
        output
    )
    assert handshake == {
        "type": "hello",
        "version": 1,
        "watch": False,
        "watch_push": True,
    }
    assert configured == {"type": "configured"}
    assert discovered == {
        "type": "source",
        "request_id": 1,
        "source": source.model_dump(),
    }
    assert scan == {"type": "scan_finished", "request_id": 1, "complete": True}
    assert metadata["chat"]["id"] == "chat"
    assert [row["ordinal"] for row in messages["rows"]] == [0, 1]
    assert messages["rows"][1]["context"] == {"kind": "parent", "id": "first"}
    assert finished == {
        "type": "read_finished",
        "request_id": 2,
        "source": source.model_dump(),
        "outcome": "complete",
    }


def test_stale_source_revision_never_emits_a_snapshot():
    source = Source(key="chat", revision="rev-1")
    newer = Source(key="chat", revision="rev-2")
    reader = input_frames(
        {"type": "hello", "version": 1},
        {"type": "configure", "roots": []},
        {"type": "read", "request_id": 1, "source": source.model_dump()},
    )
    output = BytesIO()
    serve(
        lambda roots: ([], True),
        lambda roots, accepted: (newer, Chat(id="chat")),
        reader=reader,
        writer=output,
    )
    assert list(events(output))[2:] == [
        {"type": "failed", "request_id": 1, "reason": "source_changed"}
    ]


def test_pipe_close_inside_a_frame_is_not_graceful_shutdown():
    with pytest.raises(InvalidChat, match="ended inside a frame"):
        serve(
            lambda roots: ([], True),
            lambda roots, source: (source, None),
            reader=BytesIO(PREFIX.pack(100) + b"{"),
            writer=BytesIO(),
        )


def test_incomplete_chat_keeps_last_published_revision():
    source = Source(key="chat", revision="rev-1")
    chat = Chat(
        id="chat",
        messages=[
            Message(id="repeat", role="user", text="Hello"),
            Message(id="repeat", role="assistant", text="Hi"),
        ],
    )
    reader = input_frames(
        {"type": "hello", "version": 1},
        {"type": "configure", "roots": []},
        {"type": "read", "request_id": 1, "source": source.model_dump()},
        {"type": "read", "request_id": 2, "source": source.model_dump()},
    )
    output = BytesIO()
    serve(
        lambda roots: ([], True),
        lambda roots, accepted: (accepted, chat),
        reader=reader,
        writer=output,
    )
    replies = list(events(output))[2:]
    assert [reply["type"] for reply in replies] == ["chat", "read_finished"] * 2
    assert [reply["outcome"] for reply in replies[1::2]] == ["incomplete"] * 2


def test_unmodelled_request_is_refused_not_fatal():
    source = Source(key="chat", revision="rev-1")
    reader = input_frames(
        {"type": "hello", "version": 1},
        {"type": "configure", "roots": []},
        {"type": "future_request", "request_id": 7},
        {"type": "scan", "request_id": 8},
        {"type": "stop"},
    )
    output = BytesIO()
    serve(
        lambda roots: ([source], True),
        lambda roots, accepted: (accepted, None),
        reader=reader,
        writer=output,
    )
    replies = list(events(output))
    assert replies[2] == {
        "type": "failed",
        "request_id": 7,
        "reason": "invalid_configuration",
    }
    assert replies[3]["type"] == "source"
    assert replies[4] == {
        "type": "scan_finished",
        "request_id": 8,
        "complete": True,
    }


def test_unsupported_batch_request_is_refused_and_serve_continues():
    source = Source(key="chat", revision="rev-1")
    reader = input_frames(
        {"type": "hello", "version": 1},
        {"type": "configure", "roots": []},
        {
            "type": "read_batch",
            "reads": [{"request_id": 3, "source": source.model_dump()}],
        },
        {"type": "set_parse_cache", "directory": "/tmp/cache"},
        {"type": "scan", "request_id": 4},
        {"type": "stop"},
    )
    output = BytesIO()
    serve(
        lambda roots: ([source], True),
        lambda roots, accepted: (accepted, None),
        reader=reader,
        writer=output,
    )
    replies = list(events(output))
    assert replies[2] == {"type": "failed", "reason": "invalid_configuration"}
    assert replies[3] == {"type": "parse_cache_configured", "enabled": False}
    assert replies[4]["type"] == "source"


def test_callback_exception_is_one_failed_read_not_process_death():
    source = Source(key="chat", revision="rev-1")
    calls = []

    def read(roots, accepted):
        calls.append(accepted)
        if len(calls) == 1:
            raise RuntimeError("parser exploded")
        return accepted, Chat(id="chat")

    reader = input_frames(
        {"type": "hello", "version": 1},
        {"type": "configure", "roots": []},
        {"type": "read", "request_id": 1, "source": source.model_dump()},
        {"type": "read", "request_id": 2, "source": source.model_dump()},
        {"type": "stop"},
    )
    output = BytesIO()
    serve(lambda roots: ([source], True), read, reader=reader, writer=output)
    replies = list(events(output))[2:]
    assert replies[0] == {
        "type": "failed",
        "request_id": 1,
        "reason": "read_failed",
    }
    assert replies[-1] == {
        "type": "read_finished",
        "request_id": 2,
        "source": source.model_dump(),
        "outcome": "complete",
    }


def test_read_diagnostics_reach_read_finished():
    source = Source(key="chat", revision="rev-1")
    diagnostics = ReadDiagnostics()
    diagnostics.record(
        provider="opencode",
        source="/tmp/opencode.db",
        line=4,
        column=2,
        category="data",
    )

    def read(roots, accepted):
        return accepted, Chat(id="chat"), diagnostics

    reader = input_frames(
        {"type": "hello", "version": 1},
        {"type": "configure", "roots": []},
        {"type": "read", "request_id": 9, "source": source.model_dump()},
        {"type": "stop"},
    )
    output = BytesIO()
    serve(lambda roots: ([source], True), read, reader=reader, writer=output)
    finished = list(events(output))[-1]
    assert finished["outcome"] == "incomplete"
    assert finished["malformed_records"] == 1
    assert finished["first_record_issue"]["category"] == "data"


def test_batch_reads_run_in_order_with_per_read_isolation():
    first = Source(key="a", revision="rev-1")
    second = Source(key="b", revision="rev-1")

    def read(roots, accepted):
        if accepted.key == "a":
            raise RuntimeError("broken source")
        return accepted, Chat(id="chat-b")

    reader = input_frames(
        {"type": "hello", "version": 1},
        {"type": "configure", "roots": []},
        {
            "type": "read_batch",
            "reads": [
                {"request_id": 1, "source": first.model_dump()},
                {"request_id": 2, "source": second.model_dump()},
            ],
        },
        {"type": "stop"},
    )
    output = BytesIO()
    serve(
        lambda roots: ([first, second], True),
        read,
        reader=reader,
        writer=output,
        read_batch=True,
    )
    replies = list(events(output))
    assert replies[0] == {
        "type": "hello",
        "version": 1,
        "watch": False,
        "read_batch": True,
        "watch_push": True,
    }
    finished = [
        reply for reply in replies if reply["type"] in ("read_finished", "failed")
    ]
    assert [
        (reply["request_id"], reply.get("reason", reply.get("outcome")))
        for reply in finished
    ] == [
        (1, "read_failed"),
        (2, "complete"),
    ]


def test_current_read_accepts_a_newer_revision_of_the_same_source():
    asked = Source(key="a", revision="rev-1")
    newer = Source(key="a", revision="rev-2")
    reader = input_frames(
        {"type": "hello", "version": 1},
        {"type": "configure", "roots": []},
        {
            "type": "read_current",
            "reads": [{"request_id": 5, "source": asked.model_dump()}],
        },
        {"type": "stop"},
    )
    output = BytesIO()
    serve(
        lambda roots: ([asked], True),
        lambda roots, accepted: (newer, Chat(id="chat-a")),
        reader=reader,
        writer=output,
        read_current=True,
    )
    replies = list(events(output))
    assert replies[0].get("read_current") is True
    finished = replies[-1]
    assert finished["type"] == "read_finished"
    assert finished["outcome"] == "complete"
    assert finished["source"]["revision"] == "rev-2"


def test_on_configure_receives_the_authoritative_flag():
    seen = []
    reader = input_frames(
        {"type": "hello", "version": 1},
        {"type": "configure", "roots": ["history"], "authoritative": True},
        {"type": "stop"},
    )
    output = BytesIO()
    serve(
        lambda roots: ([], True),
        lambda roots, accepted: (accepted, None),
        reader=reader,
        writer=output,
        on_configure=lambda roots, authoritative: seen.append((roots, authoritative)),
    )
    assert seen == [((Path("history"),), True)]
    assert list(events(output))[1] == {"type": "configured"}

import json
import struct
from io import BytesIO

import pytest

from mash.connector import Chat, InvalidChat, Message, Source, serve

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
    assert handshake == {"type": "hello", "version": 1, "watch": False}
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

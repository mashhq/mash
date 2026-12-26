"""Strict record validation keeps private payloads out of error messages."""

from dataclasses import replace
from typing import Any

import pytest

from mash import connector
from mash.connector.connector import _batches


@pytest.mark.parametrize(
    "field,value",
    [
        ("id", 1),
        ("id", "é" * 129),
        ("id", "line\nbreak"),
        ("role", "admin"),
        ("text", b"not text"),
        ("text", "\ud800"),
        ("at", True),
        ("at", "1000"),
        ("at", 1.0),
        ("at", 2**63),
        ("parent", 1),
        ("model", "name\n"),
    ],
)
def test_invalid_message_keeps_private_text_out_of_errors(
    field: str, value: Any
) -> None:
    chat = connector.Chat(id="chat")
    message = connector.Message(id="a", role="user", text="private dialogue")
    chat.add(message)
    # Model replacement defers validation to the transport boundary.
    chat.messages[0] = replace(message, **{field: value})
    with pytest.raises(connector.InvalidChat) as error:
        list(_batches(chat))
    assert "private dialogue" not in str(error.value)


@pytest.mark.parametrize(
    "field,value",
    [
        ("id", False),
        ("title", "é" * 2049),
        ("repository", b"url"),
        ("started_at", True),
        ("updated_at", 2**63),
        ("parent", "chat"),
    ],
)
def test_chat_metadata_is_revalidated_after_mutation(field: str, value: Any) -> None:
    chat = connector.Chat(id="chat")
    setattr(chat, field, value)
    with pytest.raises(connector.InvalidChat):
        chat.metadata()


@pytest.mark.parametrize(
    "changes",
    [
        {"is_error": 0},
        {"duration_ms": "10"},
        {"started_at": -1},
        {"arguments": {"nested": [float("nan")]}},
        {"arguments": {"nested": [float("inf")]}},
        {"arguments": {"nested": [object()]}},
    ],
)
def test_tool_inputs_are_strict_and_do_not_echo_payloads(
    changes: dict[str, Any],
) -> None:
    tool = connector.ToolCall(
        id="run", name="shell", arguments={}, result="private result"
    )
    chat = connector.Chat(id="chat", messages=[replace(tool, **changes)])
    with pytest.raises(connector.InvalidChat) as error:
        list(_batches(chat))
    assert "private result" not in str(error.value)


def test_id_derivation_distinguishes_sources_and_survives_text_edits() -> None:
    assert connector.derive_id("chat", "row:1") == connector.derive_id("chat", "row:1")
    assert connector.derive_id("chat", "row:1") != connector.derive_id("chat", "row:2")
    assert connector.derive_id("a:b", "c") != connector.derive_id("a", "b:c")


def test_only_embedded_data_and_external_metadata_travel_in_attachments() -> None:
    message = connector.Message(
        id="a",
        role="user",
        text="Files",
        attachments=[
            connector.Attachment.external(name="remote.png", media_type="image/png"),
            connector.Attachment.embedded(
                name="note.txt", media_type="text/plain", data=b"hi"
            ),
        ],
    )
    assert message.records()[0]["attachments"] == [
        {"kind": "external", "name": "remote.png", "media_type": "image/png"},
        {
            "kind": "base64",
            "name": "note.txt",
            "media_type": "text/plain",
            "data": "aGk=",
        },
    ]
    with pytest.raises(connector.InvalidChat, match="4 MiB"):
        connector.Attachment.embedded(
            name="large.bin",
            media_type="application/octet-stream",
            data=b"x" * (4 * 1024 * 1024 + 1),
        )

"""Strict record validation preserves the writer boundary and error vocabulary."""

import json
from dataclasses import replace
from pathlib import Path
from typing import Any

import pytest

from mash import exporter
from mash.exporter.status import read


@pytest.mark.parametrize(
    "field,value",
    [
        ("id", 1),
        ("id", "é" * 129),
        ("id", "line\nbreak"),
        ("role", "tool"),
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
def test_invalid_message_leaves_the_previous_file_untouched(
    tmp_path: Path, field: str, value: Any
) -> None:
    inbox = exporter.Inbox("reference", root=tmp_path)
    chat = exporter.Chat(id="chat")
    message = exporter.Message(id="a", role="user", text="private dialogue")
    chat.add(message)
    path = inbox.write(chat, complete=True)
    before = path.read_bytes()
    # Keep constructing/replacing dataclasses valid; writing owns validation.
    chat.messages[0] = replace(message, **{field: value})
    with pytest.raises(exporter.InvalidChat) as error:
        inbox.write(chat, complete=True)
    assert "private dialogue" not in str(error.value)
    assert path.read_bytes() == before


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
    chat = exporter.Chat(id="chat")
    setattr(chat, field, value)
    with pytest.raises(exporter.InvalidChat):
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
    tmp_path: Path,
    changes: dict[str, Any],
) -> None:
    tool = exporter.ToolCall(
        id="run", name="shell", arguments={}, result="private result"
    )
    inbox = exporter.Inbox("reference", root=tmp_path)
    chat = exporter.Chat(id="chat", messages=[replace(tool, **changes)])
    with pytest.raises(exporter.InvalidChat) as error:
        inbox.write(chat, complete=True)
    assert "private result" not in str(error.value)


@pytest.mark.parametrize(
    "changes",
    [
        {"checked_at": True},
        {"files": "1"},
        {"rejected": -1},
        {"omitted_problems": 1.0},
        {"problems": [{"file": True, "reason": "private report"}]},
        {"problems": [{"file": "x", "reason": "x" * 1025}]},
        {"problems": [{"file": "x", "reason": "bad"}] * 33},
    ],
)
def test_status_rejects_malformed_typed_fields(
    tmp_path: Path, changes: dict[str, Any]
) -> None:
    report = {
        "exporter": "reference",
        "checked_at": 0,
        "files": 1,
        "rejected": 0,
        "problems": [],
        "omitted_problems": 0,
    }
    path = tmp_path / "report.json"
    path.write_text(json.dumps({**report, **changes}))
    with pytest.raises(exporter.InvalidChat) as error:
        read(path, "reference")
    assert "private report" not in str(error.value)


def test_status_accepts_additive_fields_and_keeps_public_dataclasses(
    tmp_path: Path,
) -> None:
    path = tmp_path / "report.json"
    path.write_text(
        json.dumps(
            {
                "exporter": "reference",
                "checked_at": 1,
                "files": 1,
                "rejected": 1,
                "problems": [{"file": "chat", "reason": "bad", "future": True}],
                "omitted_problems": 0,
                "future": {"value": 1},
            }
        )
    )
    assert read(path, "reference") == exporter.Status(
        "reference", 1, 1, 1, (exporter.Problem("chat", "bad"),), 0
    )

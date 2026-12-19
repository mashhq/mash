import json

import pytest

from mash import connector
from mash.connector.connector import _batches


def test_parallel_results_keep_source_order_timestamps_and_identity() -> None:
    events = [
        connector.ToolCall(id="a", name="shell", arguments={}, at=100),
        connector.ToolCall(id="b", name="shell", arguments={}, at=101),
        connector.ToolResult(id="row-3", call_id="b", text="second done", at=110),
        connector.Message(
            id="row-4", role="assistant", text="One still running", at=111
        ),
        connector.ToolResult(
            id="row-5", call_id="a", text="first failed", at=120, is_error=True
        ),
    ]
    chat = connector.Chat(id="parallel")
    for event in events:
        chat.add(event)
    rows = [json.loads(row) for batch in _batches(chat) for row in batch]
    assert [row["id"] for row in rows] == [
        "a:call",
        "b:call",
        "row-3",
        "row-4",
        "row-5",
    ]
    assert [row["created_at"] for row in rows] == [100, 101, 110, 111, 120]
    assert rows[2]["tools"]["tool_results"] == [{"call_id": "b", "is_error": None}]
    assert rows[4]["tools"]["tool_results"] == [{"call_id": "a", "is_error": True}]
    assert rows[2]["role"] == rows[4]["role"] == "tool"
    assert rows[2]["dialogue_text"] == rows[4]["dialogue_text"] == ""
    assert rows[2]["context"] == {"kind": "linear"}


def test_separate_result_rejects_an_invalid_call_id_before_publication() -> None:
    chat = connector.Chat(id="invalid")
    chat.add(connector.ToolResult(id="row", call_id="", text="output"))
    with pytest.raises(connector.InvalidChat):
        list(_batches(chat))


def test_tool_execution_uses_recorded_boundaries_and_measured_duration() -> None:
    tool = connector.ToolCall(
        id="run",
        name="shell",
        arguments={},
        result="OK",
        started_at=100,
        completed_at=150,
    )
    rows = tool.records()
    execution = {
        "started_at_ms": 100,
        "completed_at_ms": 150,
        "duration_ms": 50,
        "duration_source": "execution_boundaries",
    }
    assert rows[-1]["tools"] == {
        "tool_results": [{"call_id": "run", "is_error": None, "execution": execution}]
    }
    assert rows[0]["tools"] == {
        "tool_calls": [{"call_id": "run", "name": "shell", "input": {}}]
    }
    for duration in (-1, True, 2**63):
        with pytest.raises(connector.InvalidChat, match="duration"):
            connector.ToolCall(
                id="bad", name="shell", arguments={}, duration_ms=duration
            ).records()
    with pytest.raises(connector.InvalidChat, match="completion precedes start"):
        connector.ToolCall(
            id="backwards",
            name="shell",
            arguments={},
            duration_ms=10,
            started_at=200,
            completed_at=100,
        ).records()

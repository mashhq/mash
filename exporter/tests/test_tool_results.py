import json
from pathlib import Path

import pytest

from mash import exporter


@pytest.mark.parametrize("append", [False, True])
def test_parallel_results_keep_source_order_timestamps_and_identity(
    tmp_path: Path, append: bool
) -> None:
    inbox = exporter.Inbox("reference", root=tmp_path)
    events = [
        exporter.ToolCall(id="a", name="shell", arguments={}, at=100),
        exporter.ToolCall(id="b", name="shell", arguments={}, at=101),
        exporter.ToolResult(id="row-3", call_id="b", text="second done", at=110),
        exporter.Message(
            id="row-4", role="assistant", text="One still running", at=111
        ),
        exporter.ToolResult(
            id="row-5", call_id="a", text="first failed", at=120, is_error=True
        ),
    ]
    chat = exporter.Chat(id="parallel")
    if append:
        with inbox.append(chat.id, chat) as log:
            for event in events:
                log.add(event)
        with inbox.append(chat.id, chat) as log:
            assert log.contains("row-5")
        path = next(inbox.directory.glob("*.jsonl"))
        rows = [
            record["message"]
            for line in path.read_bytes().splitlines()
            if (record := json.loads(line))["kind"] == "message"
        ]
    else:
        for event in events:
            chat.add(event)
        rows = json.loads(inbox.write(chat, complete=True).read_bytes())["messages"]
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


def test_separate_result_rejects_an_invalid_call_id_before_publication(
    tmp_path: Path,
) -> None:
    inbox = exporter.Inbox("reference", root=tmp_path)
    chat = exporter.Chat(id="invalid")
    chat.add(exporter.ToolResult(id="row", call_id="", text="output"))
    with pytest.raises(exporter.InvalidChat):
        inbox.write(chat, complete=True)
    assert not list(inbox.directory.glob("*.json"))

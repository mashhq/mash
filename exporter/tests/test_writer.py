import json
import os
from pathlib import Path
from unittest.mock import patch

import pytest

from mash import exporter
from mash.exporter import files


def chat() -> exporter.Chat:
    result = exporter.Chat(id="session/42", title="Checkout", started_at=1)
    result.add(exporter.Message(id="a", role="user", text="Fix it", parent=""))
    result.add(exporter.Message(id="b", role="assistant", text="Done", parent="a"))
    return result


def test_attachments_are_written_as_typed_sources(tmp_path: Path) -> None:
    message = exporter.Message(
        id="a",
        role="user",
        text="Files",
        attachments=[
            exporter.Attachment.external(name="remote.png", media_type="image/png"),
            exporter.Attachment.embedded(
                name="note.txt", media_type="text/plain", data=b"hi"
            ),
            exporter.Attachment.file(
                name="local.txt", media_type="text/plain", path=tmp_path / "local.txt"
            ),
        ],
    )
    path = exporter.Inbox("reference", root=tmp_path).write(
        exporter.Chat(id="chat", messages=[message]), complete=True
    )
    attachments = json.loads(path.read_bytes())["messages"][0]["attachments"]
    assert attachments == [
        {"kind": "external", "name": "remote.png", "media_type": "image/png"},
        {
            "kind": "base64",
            "name": "note.txt",
            "media_type": "text/plain",
            "data": "aGk=",
        },
        {
            "kind": "file",
            "name": "local.txt",
            "media_type": "text/plain",
            "path": str(tmp_path / "local.txt"),
        },
    ]


def test_invalid_attachment_is_rejected_without_publishing(tmp_path: Path) -> None:
    inbox = exporter.Inbox("reference", root=tmp_path)
    message = exporter.Message(
        id="a",
        role="user",
        text="File",
        attachments=[
            exporter.Attachment(
                kind="file", name="x", media_type="text/plain", path="relative"
            )
        ],
    )
    with pytest.raises(exporter.InvalidChat, match="absolute path"):
        inbox.write(exporter.Chat(id="chat", messages=[message]), complete=True)
    assert not list(inbox.directory.glob("*.json"))
    with pytest.raises(exporter.InvalidChat, match="4 MiB"):
        exporter.Attachment.embedded(
            name="large.bin",
            media_type="application/octet-stream",
            data=b"x" * (4 * 1024 * 1024 + 1),
        )


def test_provenance_requires_version_two_and_does_not_change_old_writers(
    tmp_path: Path,
) -> None:
    inbox = exporter.Inbox("reference", root=tmp_path)
    message = exporter.Message(
        id="a",
        role="user",
        text="Hello",
        participant=exporter.Participant(id="U1"),
        source_message_id="M1",
    )
    path = inbox.write(exporter.Chat(id="chat", messages=[message]), complete=True)
    document = json.loads(path.read_bytes())
    assert document["header"]["version"] == 2
    assert document["messages"][0]["source"] == {
        "participant": {"id": "U1"},
        "source_message_id": "M1",
    }
    with inbox.append("legacy", exporter.Chat(id="legacy")) as log:
        with pytest.raises(exporter.InvalidChat, match="provenance=True"):
            log.add(message)
    with inbox.append("new", exporter.Chat(id="new"), provenance=True) as log:
        log.add(message)
    path = inbox.write(exporter.Chat(id="old"), complete=True)
    assert json.loads(path.read_bytes())["header"]["version"] == 1


def test_status_reads_only_its_exporter_report(tmp_path: Path) -> None:
    inbox = exporter.Inbox("reference", root=tmp_path / "inbox")
    assert inbox.status() is None
    directory = tmp_path / "ingestion/inbox-reports"
    directory.mkdir(parents=True)
    report = {
        "exporter": "reference",
        "checked_at": 100,
        "files": 1,
        "rejected": 1,
        "problems": [{"file": "chat.json", "reason": "unsupported format"}],
        "omitted_problems": 0,
    }
    path = directory / "reference.json"
    path.write_text(json.dumps(report))
    result = inbox.status()
    assert result is not None
    assert result.checked_at == 100
    assert result.problems == (exporter.Problem("chat.json", "unsupported format"),)
    report["exporter"] = "other"
    path.write_text(json.dumps(report))
    with pytest.raises(exporter.InvalidChat, match="invalid exporter"):
        inbox.status()


def test_snapshot_replacement_keeps_identity_and_is_private(tmp_path: Path) -> None:
    inbox = exporter.Inbox("reference", root=tmp_path)
    source = chat()
    path = inbox.write(source, complete=True)
    source.messages[1] = exporter.Message(id="b", role="assistant", text="Corrected")
    assert inbox.write(source, complete=True) == path
    result = json.loads(path.read_bytes())
    assert result["header"]["chat"]["id"] == "session/42"
    assert [row["id"] for row in result["messages"]] == ["a", "b"]
    assert result["messages"][1]["content"] == "Corrected"
    assert path.parent == tmp_path / "reference"
    if os.name != "nt":
        assert path.stat().st_mode & 0o777 == 0o600


def test_failed_replace_preserves_the_previous_snapshot(tmp_path: Path) -> None:
    inbox = exporter.Inbox("reference", root=tmp_path)
    source = chat()
    path = inbox.write(source, complete=True)
    before = path.read_bytes()
    source.add(exporter.Message(id="c", role="user", text="Next"))
    with patch.object(files.os, "replace", side_effect=OSError("interrupted")):
        with pytest.raises(OSError, match="interrupted"):
            inbox.write(source, complete=True)
    assert path.read_bytes() == before
    assert not list(path.parent.glob(".writing-*"))


def test_append_recovers_both_complete_and_torn_unpublished_tails(
    tmp_path: Path,
) -> None:
    inbox = exporter.Inbox("reference", root=tmp_path)
    metadata = exporter.Chat(id="chat")
    with inbox.append("chat", metadata) as log:
        log.add(exporter.Message(id="a", role="user", text="Start"))
    path = next(inbox.directory.glob("*.jsonl"))
    committed = path.read_bytes()
    row = json.loads(committed.splitlines()[2])
    row["message"]["id"] = "unfinished"
    with path.open("ab") as stream:
        stream.write(json.dumps(row).encode() + b"\n" + b'{"kind":')
    with inbox.append("chat", metadata) as log:
        assert log.contains("a")
        assert not log.contains("unfinished")
        log.add(exporter.Message(id="b", role="assistant", text="Reply", parent="a"))
    after = path.read_bytes()
    assert after.startswith(committed)
    rows = [json.loads(line) for line in after.splitlines()]
    messages = [row["message"] for row in rows if row["kind"] == "message"]
    assert [row["id"] for row in messages] == ["a", "b"]
    assert rows[-1] == {"kind": "commit", "messages": 2}


def test_concurrent_writer_is_refused_and_lock_released(tmp_path: Path) -> None:
    inbox = exporter.Inbox("reference", root=tmp_path)
    metadata = exporter.Chat(id="chat")
    with inbox.append("chat", metadata):
        with pytest.raises(exporter.InvalidChat, match="another writer"):
            inbox.write(metadata, complete=True)
    with inbox.append("chat", metadata) as log:
        log.add(exporter.Message(id="a", role="user", text="Now"))


def test_write_corrects_a_log_without_creating_a_second_source(tmp_path: Path) -> None:
    inbox = exporter.Inbox("reference", root=tmp_path)
    metadata = exporter.Chat(id="chat")
    with inbox.append("chat", metadata) as log:
        log.add(exporter.Message(id="a", role="user", text="Old"))
    metadata.add(exporter.Message(id="a", role="user", text="New"))
    path = inbox.write(metadata, complete=True)
    assert path.suffix == ".jsonl"
    assert not list(inbox.directory.glob("*.json"))
    assert json.loads(path.read_bytes().splitlines()[1])["message"]["content"] == "New"


@pytest.mark.parametrize("name", ["../escape", "", "UPPER", "a/b", "a" * 65])
def test_exporter_name_cannot_escape_its_folder(tmp_path: Path, name: str) -> None:
    with pytest.raises(exporter.InvalidChat):
        exporter.Inbox(name, root=tmp_path)


@pytest.mark.parametrize("identity,parent", [("a", None), ("c", "missing"), ("c", "c")])
def test_invalid_addition_does_not_change_the_log(
    tmp_path: Path,
    identity: str,
    parent: str | None,
) -> None:
    inbox = exporter.Inbox("reference", root=tmp_path)
    metadata = exporter.Chat(id="chat")
    with inbox.append("chat", metadata) as log:
        log.add(exporter.Message(id="a", role="user", text="Existing"))
        path = next(inbox.directory.glob("*.jsonl"))
        before = path.read_bytes()
        with pytest.raises(exporter.InvalidChat):
            log.add(
                exporter.Message(id=identity, role="user", text="Bad", parent=parent)
            )
        assert path.read_bytes() == before


def test_tool_calls_preserve_results_outside_dialogue(tmp_path: Path) -> None:
    inbox = exporter.Inbox("reference", root=tmp_path)
    source = chat()
    source.add(
        exporter.ToolCall(
            id="run",
            name="shell",
            arguments={"cmd": "ls"},
            result="tool-only needle",
            parent="b",
            is_error=False,
        )
    )
    rows = json.loads(inbox.write(source, complete=True).read_bytes())["messages"]
    assert rows[-2]["tools"]["tool_calls"][0]["input"] == {"cmd": "ls"}
    assert rows[-1]["content"] == "tool-only needle"
    assert rows[-1]["role"] == "tool"
    assert rows[-1]["dialogue_text"] == rows[-2]["dialogue_text"] == ""


def test_tool_execution_uses_recorded_boundaries_and_measured_duration() -> None:
    tool = exporter.ToolCall(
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
        with pytest.raises(exporter.InvalidChat, match="duration"):
            exporter.ToolCall(
                id="bad", name="shell", arguments={}, duration_ms=duration
            ).records()
    with pytest.raises(exporter.InvalidChat, match="completion precedes start"):
        exporter.ToolCall(
            id="backwards",
            name="shell",
            arguments={},
            duration_ms=10,
            started_at=200,
            completed_at=100,
        ).records()


def test_id_derivation_distinguishes_sources_and_survives_text_edits() -> None:
    assert exporter.derive_id("chat", "row:1") == exporter.derive_id("chat", "row:1")
    assert exporter.derive_id("chat", "row:1") != exporter.derive_id("chat", "row:2")
    assert exporter.derive_id("a:b", "c") != exporter.derive_id("a", "b:c")


def test_failed_sync_closes_the_handle_to_further_mutations(tmp_path: Path) -> None:
    inbox = exporter.Inbox("reference", root=tmp_path)
    with inbox.append("chat", exporter.Chat(id="chat")) as log:
        with patch("mash.exporter.log.os.fsync", side_effect=OSError("disk")):
            with pytest.raises(OSError, match="disk"):
                log.add(exporter.Message(id="a", role="user", text="Ambiguous"))
        with pytest.raises(exporter.InvalidChat, match="reopen"):
            log.add(exporter.Message(id="b", role="user", text="Later"))

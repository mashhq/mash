import json
import os
from importlib.resources import files
from pathlib import Path

import jsonschema

from mash import exporter


def test_python_writers_match_the_rust_generated_schema(tmp_path: Path) -> None:
    schemas = files("mash.exporter").joinpath("schemas")
    snapshot_schema = json.loads(schemas.joinpath("snapshot.json").read_text())
    record_schema = json.loads(schemas.joinpath("record.json").read_text())
    inbox = exporter.Inbox("reference", root=tmp_path)
    origin = exporter.ChatOrigin(
        platform="slack", conversation="thread", channel_id="C1", thread_id="T1"
    )
    chat = exporter.Chat(
        id="snapshot", title="Schema", parent="parent", started_at=1, origin=origin
    )
    chat.add(
        exporter.Message(
            id="a",
            role="user",
            text="Hello",
            parent="",
            participant=exporter.Participant(id="U1", name="James"),
            source_message_id="M1",
        )
    )
    chat.add(exporter.Message(id="b", role="assistant", text="Reply", model="example"))
    chat.add(
        exporter.Message(
            id="attachment",
            role="user",
            text="See the files",
            attachments=[
                exporter.Attachment.external(name="image.png", media_type="image/png"),
                exporter.Attachment.embedded(
                    name="notes.txt", media_type="text/plain", data=b"example"
                ),
            ],
        )
    )
    chat.add(
        exporter.ToolCall(id="call", name="test", arguments={"value": 1}, result="OK")
    )
    snapshot = json.loads(inbox.write(chat, complete=True).read_bytes())
    jsonschema.Draft202012Validator(snapshot_schema).validate(snapshot)
    with inbox.append("log", exporter.Chat(id="log", origin=origin)) as log:
        for message in chat.messages:
            log.add(message)
    for line in next(inbox.directory.glob("*.jsonl")).read_bytes().splitlines():
        jsonschema.Draft202012Validator(record_schema).validate(json.loads(line))


def test_examples_match_the_files_read_by_rust(tmp_path: Path) -> None:
    inbox = exporter.Inbox("reference", root=tmp_path)
    origin = exporter.ChatOrigin(
        platform="slack", conversation="thread", channel_id="C1", thread_id="T1"
    )
    chat = exporter.Chat(
        id="shared", title="Cross-language fixture", started_at=1000, origin=origin
    )
    chat.add(
        exporter.Message(
            id="one",
            role="user",
            text="Hello",
            parent="",
            at=1000,
            participant=exporter.Participant(id="U1"),
            source_message_id="M1",
            attachments=[
                exporter.Attachment.external(name="image.png", media_type="image/png")
            ],
        )
    )
    chat.add(exporter.Message(id="two", role="assistant", text="Reply", parent="one"))
    chat.add(
        exporter.ToolCall(
            id="run",
            name="shell",
            arguments={"cmd": "test"},
            result="tool-only needle",
            parent="two",
        )
    )
    snapshot = inbox.write(chat, complete=True).read_bytes()
    with inbox.append(
        "append", exporter.Chat(id="append", started_at=1000, origin=origin)
    ) as log:
        for message in chat.messages:
            log.add(message)
    append = next(inbox.directory.glob("*.jsonl")).read_bytes()
    for name, data in [("snapshot.json", snapshot), ("append.jsonl", append)]:
        path = Path(__file__).parent / "fixtures" / name
        if os.environ.get("MASH_WRITE_EXPORTER_FIXTURES"):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
        assert path.read_bytes() == data

import json
from importlib.resources import files
from pathlib import Path

import jsonschema

from mash import connector
from mash.connector.connector import _batches


def test_legacy_fixtures_match_the_rust_generated_schema() -> None:
    schemas = files("mash.connector").joinpath("schemas")
    snapshot_schema = json.loads(schemas.joinpath("snapshot.json").read_text())
    record_schema = json.loads(schemas.joinpath("record.json").read_text())
    fixtures = Path(__file__).parent / "fixtures"
    snapshot = json.loads((fixtures / "snapshot.json").read_bytes())
    jsonschema.Draft202012Validator(snapshot_schema).validate(snapshot)
    for line in (fixtures / "append.jsonl").read_bytes().splitlines():
        jsonschema.Draft202012Validator(record_schema).validate(json.loads(line))


def test_pipe_chat_and_messages_match_the_legacy_export_read_by_rust() -> None:
    origin = connector.ChatOrigin(
        platform="slack", conversation="thread", channel_id="C1", thread_id="T1"
    )
    chat = connector.Chat(
        id="shared", title="Cross-language fixture", started_at=1000, origin=origin
    )
    chat.add(
        connector.Message(
            id="one",
            role="user",
            text="Hello",
            parent="",
            at=1000,
            participant=connector.Participant(id="U1"),
            source_message_id="M1",
            attachments=[
                connector.Attachment.external(name="image.png", media_type="image/png")
            ],
        )
    )
    chat.add(connector.Message(id="two", role="assistant", text="Reply", parent="one"))
    chat.add(
        connector.ToolCall(
            id="run",
            name="shell",
            arguments={"cmd": "test"},
            result="tool-only needle",
            parent="two",
        )
    )
    snapshot_path = Path(__file__).parent / "fixtures" / "snapshot.json"
    snapshot = json.loads(snapshot_path.read_bytes())
    assert chat.metadata() == snapshot["header"]["chat"]
    assert [json.loads(row) for batch in _batches(chat) for row in batch] == snapshot[
        "messages"
    ]

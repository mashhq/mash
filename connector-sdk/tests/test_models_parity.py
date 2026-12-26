from mash.connector import Chat, ChatStart, Message, SubagentInfo


def test_chat_metadata_carries_builtin_fields() -> None:
    chat = Chat(
        id="chat-1",
        source_session="session-9",
        main_project="/work/main",
        ssh_copy=True,
        subagent=SubagentInfo(
            parent="chat-0",
            label="research",
            role="explorer",
            depth=1,
            finished=True,
            spawn_call_id="call-7",
        ),
        started=ChatStart(mode="headless", via="exec"),
    )
    metadata = chat.metadata()
    assert metadata["source_session"] == "session-9"
    assert metadata["main_project"] == "/work/main"
    assert metadata["ssh_copy"] is True
    assert metadata["subagent"] == {
        "parent_chat_id": "chat-0",
        "label": "research",
        "role": "explorer",
        "depth": 1,
        "finished": True,
        "spawn_call_id": "call-7",
    }
    assert metadata["started"] == {"mode": "headless", "via": "exec"}


def test_chat_metadata_omits_unset_builtin_fields() -> None:
    metadata = Chat(id="chat-1").metadata()
    for key in ("source_session", "main_project", "ssh_copy", "started"):
        assert key not in metadata


def test_unknown_start_is_omitted() -> None:
    metadata = Chat(id="chat-1", started=ChatStart()).metadata()
    assert "started" not in metadata


def test_parent_convenience_still_maps_to_subagent() -> None:
    metadata = Chat(id="chat-1", parent="chat-0").metadata()
    assert metadata["subagent"] == {"parent_chat_id": "chat-0"}


def test_message_dialogue_origin_and_requested_model() -> None:
    message = Message(
        id="m1",
        role="user",
        text="full context",
        dialogue_text="",
        origin="harness",
        model_requested="gpt-test",
    )
    (record,) = message.records()
    assert record["dialogue_text"] == ""
    assert record["origin"] == "harness"
    assert record["tools"] == {"model": {"requested": "gpt-test"}}


def test_message_person_origin_is_the_wire_default() -> None:
    (record,) = Message(id="m1", role="user", text="hi", origin="person").records()
    assert "origin" not in record
    assert record["dialogue_text"] is None


def test_message_observed_and_requested_model_together() -> None:
    message = Message(
        id="m1",
        role="assistant",
        text="hi",
        model="observed-1",
        model_requested="requested-1",
    )
    (record,) = message.records()
    assert record["tools"] == {
        "model": {"observed": "observed-1", "requested": "requested-1"}
    }

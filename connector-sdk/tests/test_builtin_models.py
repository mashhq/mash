"""Stage 1 SDK additions: wire-exact identities, revisions, tool activity.

The built-in readers emit checkpoint fingerprints as revisions (empty for
a plain file source), stable_id identities, and native-shaped tool
activity on their messages. These tests pin the SDK support for all three.
"""

import pytest
from blake3 import blake3

from mash import connector
from mash.connector import stable_id


def test_stable_id_matches_the_rust_construction() -> None:
    digest = blake3()
    digest.update(b"session")
    digest.update(b"\x00")
    digest.update(b"copilot")
    digest.update(b"\x00")
    digest.update(b"session-1")
    assert stable_id("session", ["copilot", "session-1"]) == digest.hexdigest()[:24]
    assert len(stable_id("message", ["a", "b", "c"])) == 24
    assert stable_id("message", ["a", "b"]) != stable_id("message", ["a", "c"])
    assert stable_id("message", ["ab"]) != stable_id("message", ["a", "b"])


def test_source_revision_may_be_empty_but_not_unbounded() -> None:
    source = connector.Source(key="abc", revision="")
    assert source.revision == ""
    with pytest.raises(ValueError):
        connector.Source(key="abc", revision="x" * 257)
    with pytest.raises(ValueError):
        connector.Source(key="abc", revision="bad\trevision")
    with pytest.raises(ValueError):
        connector.Source(key="", revision="")


def test_message_tool_activity_uses_the_native_shape() -> None:
    message = connector.Message(
        id="m1",
        role="assistant",
        text="Tool: shell\n{}",
        dialogue_text="",
        tool_calls=[connector.ToolCallActivity(name="shell", call_id="c1", input={})],
    )
    (record,) = message.records()
    assert record["tools"] == {
        "tool_calls": [{"name": "shell", "call_id": "c1", "input": {}}]
    }
    result = connector.Message(
        id="m2",
        role="tool",
        text="output",
        dialogue_text="",
        tool_results=[
            connector.ToolResultActivity(
                call_id="c1",
                is_error=False,
                execution=connector.Execution(
                    status="completed",
                    started_at=1000,
                    completed_at=1250,
                    duration_ms=250,
                    duration_source="execution_boundaries",
                ),
            )
        ],
    )
    (record,) = result.records()
    assert record["tools"] == {
        "tool_results": [
            {
                "call_id": "c1",
                "is_error": False,
                "execution": {
                    "status": "completed",
                    "duration_ms": 250,
                    "started_at_ms": 1000,
                    "completed_at_ms": 1250,
                    "duration_source": "execution_boundaries",
                },
            }
        ]
    }


def test_tool_call_input_distinguishes_absent_from_explicit_null() -> None:
    # The Rust ToolCall keeps a present JSON null input distinct from no
    # input at all; the wire form must be able to say both.
    absent = connector.ToolCallActivity(name="shell", call_id="c1")
    assert "input" not in absent.wire()
    explicit_null = connector.ToolCallActivity(
        name="shell", call_id="c1", input=None, input_present=True
    )
    assert explicit_null.wire()["input"] is None
    message = connector.Message(
        id="m3",
        role="assistant",
        text="Tool: shell\nnull",
        dialogue_text="",
        tool_calls=[explicit_null],
    )
    (record,) = message.records()
    assert record["tools"] == {
        "tool_calls": [{"name": "shell", "call_id": "c1", "input": None}]
    }


def test_execution_invariants() -> None:
    # The SDK defers validation to the transport boundary, so the
    # invariants fire when a carrying message is serialised.
    def serialise(execution: connector.Execution) -> None:
        message = connector.Message(
            id="m",
            role="tool",
            text="output",
            dialogue_text="",
            tool_results=[
                connector.ToolResultActivity(call_id="c", execution=execution)
            ],
        )
        message.records()

    with pytest.raises(ValueError):
        serialise(connector.Execution(duration_ms=10))
    with pytest.raises(ValueError):
        serialise(connector.Execution(duration_source="provider"))
    with pytest.raises(ValueError):
        serialise(
            connector.Execution(
                started_at=1000,
                completed_at=1250,
                duration_ms=200,
                duration_source="execution_boundaries",
            )
        )
    with pytest.raises(ValueError):
        serialise(
            connector.Execution(duration_ms=1, duration_source="message_boundaries")
        )

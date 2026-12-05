import pytest
from pydantic import ValidationError

from mash.insights import AnalyticsError, connect
from mash.insights.models import SnapshotScope, ToolCall, ToolExecution
from mash.insights.selection import select_snapshot


@pytest.fixture
def tool_snapshot(snapshot):
    base = snapshot.messages[0]
    snapshot.messages.extend(
        [
            base.model_copy(
                update={
                    "id": "call",
                    "ordinal": 1,
                    "role": "assistant",
                    "created_at": 1000,
                    "model_id": "observed-model",
                    "requested_model_id": "requested-model",
                }
            ),
            base.model_copy(
                update={
                    "id": "result",
                    "ordinal": 2,
                    "role": "tool",
                    "created_at": 2000,
                }
            ),
        ]
    )
    snapshot.tool_calls = [
        ToolCall(
            source_id="laptop",
            id="activity",
            chat_id="same-chat",
            turn_id="t1",
            call_id="call-1",
            tool_name="shell",
            tool_kind="commandExecution",
            call_message_id="call",
            result_message_id="result",
            status="completed",
            duration_ms=15,
            started_at=1100,
            completed_at=1115,
            duration_source="provider",
            duration_message_id="result",
            pairing_status="paired",
            duration_status="measured",
            call_execution=ToolExecution(
                status="completed",
                duration_ms=10,
                started_at_ms=1100,
                completed_at_ms=1110,
                duration_source="provider",
            ),
            result_execution=ToolExecution(
                status="completed",
                duration_ms=15,
                started_at_ms=1100,
                completed_at_ms=1115,
                duration_source="provider",
            ),
        )
    ]
    return snapshot


def test_logical_model_and_tool_columns(tool_snapshot):
    with connect(snapshot=tool_snapshot) as session:
        assert session.sql("""
            SELECT model_id, requested_model_id FROM messages WHERE id='call'
        """).rows == [["observed-model", "requested-model"]]
        result = session.sql("""
            SELECT tool_name, duration_ms, duration_ms / 1000.0 AS seconds,
                   epoch_ms(started_at), epoch_ms(completed_at), duration_source,
                   duration_message_id, pairing_status, duration_status
            FROM tool_calls
        """)
        assert result.rows == [
            ["shell", 15, 0.015, 1100, 1115, "provider", "result", "paired", "measured"]
        ]
        fields = {column.name for column in session.describe("tool_calls").columns}
        assert "call_execution" not in fields
        assert "result_execution" not in fields
        assert session.sql("SELECT is_subagent FROM chats").rows == [[False], [False]]


def test_old_snapshots_retain_unknown_model_and_empty_tool_table(snapshot):
    with connect(snapshot=snapshot) as session:
        assert session.sql(
            "SELECT model_id, requested_model_id FROM messages"
        ).rows == [[None, None]]
        assert session.sql("SELECT count(*) FROM tool_calls").rows == [[0]]


def test_scope_recomputes_duration_from_retained_call(tool_snapshot):
    scoped = select_snapshot(tool_snapshot, SnapshotScope(start=1000, end=2000))
    row = scoped.tool_calls[0]
    assert row.call_message_id == "call" and row.result_message_id is None
    assert row.result_execution is None
    assert row.duration_ms == 10
    assert row.duration_message_id == "call"
    assert row.pairing_status == "call_only"
    assert row.tool_name == "shell"
    with connect(snapshot=scoped) as session:
        assert session.sql("SELECT duration_ms FROM tool_calls").rows == [[10]]


def test_scope_result_only_drops_call_owned_names(tool_snapshot):
    scoped = select_snapshot(tool_snapshot, SnapshotScope(start=2000, end=2001))
    row = scoped.tool_calls[0]
    assert row.call_message_id is None and row.result_message_id == "result"
    assert row.call_execution is None
    assert row.duration_ms == 15
    assert row.duration_message_id == "result"
    assert row.pairing_status == "result_only"
    assert row.tool_name is None and row.tool_kind is None
    with connect(snapshot=scoped) as session:
        assert session.sql("SELECT count(*) FROM tool_calls").rows == [[1]]


def test_scope_never_invents_duration_from_separate_endpoints(tool_snapshot):
    row = tool_snapshot.tool_calls[0]
    row.call_execution = ToolExecution(started_at_ms=1100)
    row.result_execution = ToolExecution(completed_at_ms=1115)
    row.duration_ms = row.duration_source = row.duration_message_id = None
    row.duration_status = "missing"
    scoped = select_snapshot(tool_snapshot, SnapshotScope(start=1000, end=2000))
    assert scoped.tool_calls[0].duration_ms is None
    assert scoped.tool_calls[0].duration_status == "missing"


def test_ambiguous_pairing_stays_explicit_after_selection(tool_snapshot):
    row = tool_snapshot.tool_calls[0]
    row.pairing_status = row.duration_status = "ambiguous"
    row.duration_ms = row.duration_source = row.duration_message_id = None
    selected = select_snapshot(tool_snapshot, SnapshotScope(start=1000, end=2000))
    assert selected.tool_calls[0].duration_status == "ambiguous"
    assert selected.tool_calls[0].duration_ms is None
    assert selected.tool_calls[0].call_execution is not None
    assert selected.tool_calls[0].call_execution.duration_ms == 10


def test_tool_references_and_measurement_coverage_are_validated(tool_snapshot):
    tool_snapshot.tool_calls[0].duration_message_id = "unknown"
    with pytest.raises(AnalyticsError, match="duration evidence"):
        connect(snapshot=tool_snapshot)
    values = tool_snapshot.tool_calls[0].model_dump()
    values["duration_ms"] = None
    with pytest.raises(ValidationError, match="Measured tools"):
        ToolCall.model_validate(values)
    values["duration_status"] = "missing"
    with pytest.raises(ValidationError, match="Unknown tool durations"):
        ToolCall.model_validate(values)


def test_tool_ids_are_qualified_by_source(tool_snapshot):
    tool_snapshot.turns.append(
        tool_snapshot.turns[0].model_copy(update={"source_id": "server"})
    )
    tool_snapshot.messages.extend(
        message.model_copy(update={"source_id": "server"})
        for message in list(tool_snapshot.messages)
        if message.id in {"call", "result"}
    )
    tool_snapshot.tool_calls.append(
        tool_snapshot.tool_calls[0].model_copy(
            update={"source_id": "server", "tool_name": "other-shell"}
        )
    )
    with connect(snapshot=tool_snapshot) as session:
        assert session.sql("""
            SELECT c.agent, t.tool_name, count(*)
            FROM tool_calls t
            JOIN chats c ON c.source_id=t.source_id AND c.id=t.chat_id
            GROUP BY c.agent, t.tool_name ORDER BY c.agent
        """).rows == [["claude-code", "other-shell", 1], ["codex", "shell", 1]]
    selected = select_snapshot(tool_snapshot, SnapshotScope(sources=["server"]))
    assert len(selected.tool_calls) == 1
    assert selected.tool_calls[0].tool_name == "other-shell"

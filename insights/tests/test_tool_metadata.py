import pytest
from pydantic import ValidationError

from mash.insights import AnalyticsError
from mash.insights.dataset import validate_identity
from mash.insights.models import QueryScope, ToolCall, ToolExecution
from mash.insights.schema import describe_schema
from mash.insights.selection import select_dataset


@pytest.fixture
def tool_dataset(dataset):
    base = dataset.messages[0]
    dataset.messages.extend(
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
    dataset.tool_calls = [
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
    return dataset


def test_logical_model_and_tool_columns(tool_dataset):
    validate_identity(tool_dataset)
    message = next(row for row in tool_dataset.messages if row.id == "call")
    assert (message.model_id, message.requested_model_id) == (
        "observed-model",
        "requested-model",
    )
    row = tool_dataset.tool_calls[0]
    assert row.duration_ms == 15
    assert row.started_at == 1100 and row.completed_at == 1115
    fields = {
        column.name
        for table in describe_schema().tables
        if table.name == "tool_calls"
        for column in table.columns
    }
    assert "call_execution" not in fields
    assert "result_execution" not in fields


def test_old_datasets_retain_unknown_model_and_empty_tool_table(dataset):
    validate_identity(dataset)
    assert dataset.messages[0].model_id is None
    assert dataset.messages[0].requested_model_id is None
    assert dataset.tool_calls == []


def test_scope_recomputes_duration_from_retained_call(tool_dataset):
    scoped = select_dataset(tool_dataset, QueryScope(start=1000, end=2000))
    row = scoped.tool_calls[0]
    assert row.call_message_id == "call" and row.result_message_id is None
    assert row.result_execution is None
    assert row.duration_ms == 10
    assert row.duration_message_id == "call"
    assert row.pairing_status == "call_only"
    assert row.tool_name == "shell"
    validate_identity(scoped)


def test_scope_result_only_drops_call_owned_names(tool_dataset):
    scoped = select_dataset(tool_dataset, QueryScope(start=2000, end=2001))
    row = scoped.tool_calls[0]
    assert row.call_message_id is None and row.result_message_id == "result"
    assert row.call_execution is None
    assert row.duration_ms == 15
    assert row.duration_message_id == "result"
    assert row.pairing_status == "result_only"
    assert row.tool_name is None and row.tool_kind is None
    validate_identity(scoped)


def test_scope_never_invents_duration_from_separate_endpoints(tool_dataset):
    row = tool_dataset.tool_calls[0]
    row.call_execution = ToolExecution(started_at_ms=1100)
    row.result_execution = ToolExecution(completed_at_ms=1115)
    row.duration_ms = row.duration_source = row.duration_message_id = None
    row.duration_status = "missing"
    scoped = select_dataset(tool_dataset, QueryScope(start=1000, end=2000))
    assert scoped.tool_calls[0].duration_ms is None
    assert scoped.tool_calls[0].duration_status == "missing"


def test_ambiguous_pairing_stays_explicit_after_selection(tool_dataset):
    row = tool_dataset.tool_calls[0]
    row.pairing_status = row.duration_status = "ambiguous"
    row.duration_ms = row.duration_source = row.duration_message_id = None
    selected = select_dataset(tool_dataset, QueryScope(start=1000, end=2000))
    assert selected.tool_calls[0].duration_status == "ambiguous"
    assert selected.tool_calls[0].duration_ms is None
    assert selected.tool_calls[0].call_execution is not None
    assert selected.tool_calls[0].call_execution.duration_ms == 10


def test_tool_references_and_measurement_coverage_are_validated(tool_dataset):
    tool_dataset.tool_calls[0].duration_message_id = "unknown"
    with pytest.raises(AnalyticsError, match="duration evidence"):
        validate_identity(tool_dataset)
    values = tool_dataset.tool_calls[0].model_dump()
    values["duration_ms"] = None
    with pytest.raises(ValidationError, match="Measured tools"):
        ToolCall.model_validate(values)
    values["duration_status"] = "missing"
    with pytest.raises(ValidationError, match="Unknown tool durations"):
        ToolCall.model_validate(values)


def test_tool_ids_are_qualified_by_source(tool_dataset):
    tool_dataset.turns.append(
        tool_dataset.turns[0].model_copy(update={"source_id": "server"})
    )
    tool_dataset.messages.extend(
        message.model_copy(update={"source_id": "server"})
        for message in list(tool_dataset.messages)
        if message.id in {"call", "result"}
    )
    tool_dataset.tool_calls.append(
        tool_dataset.tool_calls[0].model_copy(
            update={"source_id": "server", "tool_name": "other-shell"}
        )
    )
    validate_identity(tool_dataset)
    selected = select_dataset(tool_dataset, QueryScope(sources=["server"]))
    assert len(selected.tool_calls) == 1
    assert selected.tool_calls[0].tool_name == "other-shell"


def derived(tool_dataset):
    row = tool_dataset.tool_calls[0]
    row.call_execution = row.result_execution = None
    row.status = None
    row.duration_ms, row.started_at, row.completed_at = 1000, 1000, 2000
    row.duration_source, row.duration_status = "message_boundaries", "derived"
    return row


def test_derived_duration_is_named_apart_from_a_measured_one(tool_dataset):
    row = derived(tool_dataset)
    validate_identity(tool_dataset)
    ToolCall.model_validate(row.model_dump())
    for change in (
        {"duration_status": "measured"},
        {"duration_source": "provider"},
        {"duration_ms": None},
    ):
        with pytest.raises(ValidationError):
            ToolCall.model_validate(row.model_dump() | change)
    # Mash's estimate is never one of an agent's recorded observations.
    with pytest.raises(ValidationError):
        ToolExecution.model_validate(
            {"duration_ms": 1, "duration_source": "message_boundaries"}
        )


def test_scope_keeps_a_derived_duration_only_with_both_messages(tool_dataset):
    derived(tool_dataset)
    whole = select_dataset(tool_dataset, QueryScope(start=1000, end=2001))
    assert whole.tool_calls[0].duration_status == "derived"
    assert whole.tool_calls[0].duration_ms == 1000
    scoped = select_dataset(tool_dataset, QueryScope(start=1000, end=2000))
    row = scoped.tool_calls[0]
    assert row.pairing_status == "call_only"
    assert row.duration_status == "missing"
    assert row.duration_ms is None and row.duration_source is None
    assert row.started_at == 1000 and row.completed_at is None
    validate_identity(scoped)
    late = select_dataset(tool_dataset, QueryScope(start=2000, end=2001))
    assert late.tool_calls[0].started_at is None
    assert late.tool_calls[0].duration_status == "missing"


def test_dated_scope_keeps_a_tool_turn_only_through_a_selected_member(tool_dataset):
    turn = tool_dataset.turns[0].id
    for message in tool_dataset.messages:
        if message.id in {"call", "result"}:
            message.turn_id = None
    tool_dataset.tool_calls[0].turn_id = turn
    validate_identity(tool_dataset)
    assert select_dataset(tool_dataset, QueryScope()).tool_calls[0].turn_id == turn
    dated = select_dataset(tool_dataset, QueryScope(start=1000, end=2001))
    assert dated.tool_calls[0].turn_id is None
    validate_identity(dated)

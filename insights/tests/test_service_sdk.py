import threading

import orjson
import pytest
from pydantic import ValidationError

from mash.insights import AnalysisScope, AnalyticsError, Limits, connect
from mash.insights.builder_result import BuilderResponse, Timing
from mash.insights.models import Chat, Message, QueryRequest
from mash.insights.schema import describe_schema
from mash.insights.service import Revision


def test_query_uses_service_without_loading_history(monkeypatch, result_fixture):
    calls = []
    expected = result_fixture([("n", "BIGINT")], [[2]])

    def invoke(command, payload, **bounds):
        calls.append((command, orjson.loads(payload), bounds))
        return expected.model_dump_json().encode()

    monkeypatch.setattr("mash.insights.source.invoke", invoke)
    nodes = ["laptop"]
    cancelled = threading.Event()
    with connect(
        config="config file.toml",
        executable="custom mash",
        nodes=nodes,
        scope=AnalysisScope(projects=("mash",)),
        exclude_subagents=True,
    ) as session:
        nodes.append("other")
        result = session.sql(
            "SELECT count(*) AS n FROM chats WHERE agent=$agent",
            {"agent": "codex"},
            limits=Limits(max_rows=5, max_bytes=2048),
            cancel_event=cancelled,
        )
    assert result == expected
    assert len(calls) == 1
    command, payload, bounds = calls[0]
    assert command == [
        "custom mash",
        "--config",
        "config file.toml",
        "query",
        "--insights-request",
    ]
    query = QueryRequest.model_validate(payload)
    assert query.nodes == ["laptop"]
    assert query.parameters == {"agent": "codex"}
    assert query.selection is not None
    assert query.selection.projects == ["mash"]
    assert query.selection.exclude_subagents
    assert query.limits.max_rows == 5
    assert bounds["maximum"] == 2048
    assert bounds["cancel_event"] is cancelled
    assert "dataset" not in payload


@pytest.mark.parametrize("value", [None, True, 2**63 - 1, -3, 0.125, "';--\né"])
def test_parameters_are_transported_without_sql_interpolation(
    monkeypatch, result_fixture, value
):
    def invoke(command, payload, **bounds):
        request = orjson.loads(payload)
        assert request["sql"] == "SELECT $value AS v"
        assert request["parameters"] == {"value": value}
        return result_fixture([("v", "TEXT")], [[value]]).model_dump_json().encode()

    monkeypatch.setattr("mash.insights.source.invoke", invoke)
    assert connect().sql("SELECT $value AS v", {"value": value}).rows == [[value]]


@pytest.mark.parametrize("value", [2**63, float("nan"), float("inf"), []])
def test_invalid_parameters_rejected_before_service(value):
    with pytest.raises((ValueError, ValidationError)):
        connect(executable="must-not-run").sql("SELECT $v", {"v": value})


def test_schema_and_revision_do_not_fetch_records(monkeypatch, dataset):
    calls = []

    def invoke(command, payload, **bounds):
        request = orjson.loads(payload)
        calls.append(request["operation"])
        result = (
            describe_schema()
            if request["operation"] == "schema"
            else Revision(
                source_revision=dataset.source_revision, sources=dataset.sources
            )
        )
        return result.model_dump_json().encode()

    monkeypatch.setattr("mash.insights.source.invoke", invoke)
    with connect(nodes=["server"]) as session:
        assert "messages" in session.tables()
        assert session.describe("chats").columns[0].name == "source_id"
        assert session.revision().source_revision == "fixture-v1"
    assert calls == ["schema", "schema", "revision"]


@pytest.mark.parametrize(
    ("name", "model", "extra_fields"),
    [
        ("chats", Chat, [("node", "TEXT")]),
        (
            "messages",
            Message,
            [
                ("dialogue_characters", "BIGINT"),
                ("has_dialogue", "BOOLEAN"),
                ("node", "TEXT"),
                ("content_fingerprint", "TEXT"),
            ],
        ),
    ],
)
def test_logical_schema_appends_derived_columns_in_backend_order(
    name, model, extra_fields
):
    table = next(table for table in describe_schema().tables if table.name == name)
    assert [column.name for column in table.columns] == [
        *model.model_fields,
        *(name for name, _ in extra_fields),
    ]
    assert [
        (column.name, column.type) for column in table.columns[-len(extra_fields) :]
    ] == extra_fields
    assert all(name not in model.model_fields for name, _ in extra_fields)


def test_closed_session_rejects_all_service_operations():
    session = connect(executable="must-not-run")
    session.close()
    for action in (
        lambda: session.sql("SELECT 1"),
        session.tables,
        session.revision,
        session.dataset,
        session.preview_analysis,
    ):
        with pytest.raises(AnalyticsError, match="closed"):
            action()


def test_dataset_read_is_explicit(monkeypatch, dataset):
    dataset.warnings = ["Selected text represents NUL characters with ␀."]

    def invoke(command, payload, **bounds):
        request = orjson.loads(payload)
        assert request["operation"] == "source"
        assert request["nodes"] == ["server"]
        assert request["selection"]["agents"] == ["codex"]
        return dataset.model_dump_json().encode()

    monkeypatch.setattr("mash.insights.source.invoke", invoke)
    with connect(nodes=["server"], scope=AnalysisScope(agents=("codex",))) as session:
        assert session.dataset() == dataset


def test_service_failure_is_preserved(monkeypatch):
    def unavailable(*args, **kwargs):
        raise AnalyticsError("service_unavailable", "Mash service is unreachable.")

    monkeypatch.setattr("mash.insights.source.invoke", unavailable)
    with pytest.raises(AnalyticsError) as error:
        connect().sql("SELECT 1")
    assert error.value.code == "service_unavailable"


def test_incompatible_response_is_typed(monkeypatch):
    monkeypatch.setattr("mash.insights.source.invoke", lambda *a, **k: b"{}")
    with pytest.raises(AnalyticsError) as error:
        connect().sql("SELECT 1")
    assert error.value.code == "invalid_response"


def test_activity_sessions_uses_builder_and_consistent_coverage(
    monkeypatch, result_fixture
):
    calls = []

    def invoke(command, payload, **bounds):
        query = orjson.loads(payload)
        calls.append(query)
        if len(calls) == 1:
            assert query["operation"] == "builder_query"
            assert query["request"]["grain"] == "sessions"
            assert query["request"]["session"] == {"idle_minutes": 0.5}
            assert query["request"]["select"] == [
                "source_id",
                "chat_id",
                "session_number",
                "started_at",
                "ended_at",
                "elapsed_minutes",
                "message_count",
                "agent",
                "project",
                "machine",
            ]
            assert query["request"]["order_by"] == [
                {"field": field, "direction": "asc"}
                for field in ("source_id", "chat_id", "session_number")
            ]
            return (
                BuilderResponse(
                    version=1,
                    result=result_fixture([("elapsed_minutes", "FLOAT8")], [[1.5]]),
                    timing_ms=Timing(queue=0.0, database=1.0, total=2.0),
                    advice=[],
                )
                .model_dump_json()
                .encode()
            )
        assert query["sql"] == (
            "SELECT count(*) AS missing FROM messages WHERE created_at IS NULL"
        )
        return result_fixture([("missing", "BIGINT")], [[2]]).model_dump_json().encode()

    monkeypatch.setattr("mash.insights.source.invoke", invoke)
    result = connect().activity_sessions(idle_minutes=0.5)
    assert result.rows == [[1.5]]
    assert "Excluded 2 messages" in result.warnings[-1]


def test_activity_sessions_rejects_mixed_revisions(monkeypatch, result_fixture):
    count = 0

    def invoke(command, payload, **bounds):
        nonlocal count
        count += 1
        result = result_fixture([("n", "BIGINT")], [[0]])
        result.provenance.source_revision = str(count)
        if count == 1:
            return (
                BuilderResponse(
                    version=1,
                    result=result,
                    timing_ms=Timing(queue=0.0, database=1.0, total=2.0),
                    advice=[],
                )
                .model_dump_json()
                .encode()
            )
        return result.model_dump_json().encode()

    monkeypatch.setattr("mash.insights.source.invoke", invoke)
    with pytest.raises(AnalyticsError) as error:
        connect().activity_sessions()
    assert error.value.code == "source_changed"


def test_cancelled_service_request_never_launches(tmp_path):
    cancelled = threading.Event()
    cancelled.set()
    with pytest.raises(AnalyticsError) as error:
        connect(executable=str(tmp_path / "must-not-launch")).sql(
            "SELECT 1", cancel_event=cancelled
        )
    assert error.value.code == "cancelled"

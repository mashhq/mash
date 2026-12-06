import threading

import orjson
import pytest
from pydantic import TypeAdapter, ValidationError

from mash.insights import (
    AnalysisScope,
    AnalyticsError,
    BuilderResult,
    BuilderSpec,
    ChartSpec,
    Comparison,
    Contains,
    Limits,
    Membership,
    NullCheck,
    QueryResult,
    any_of,
    connect,
    negate,
)
from mash.insights.builder_models import Advice, BuilderCatalog, Example, InspectRequest
from mash.insights.builder_result import BuilderQueryRequest, BuilderResponse, Timing


def response(result):
    return (
        BuilderResponse(
            version=1,
            result=result,
            timing_ms=Timing(queue=1.0, database=20.0, total=22.0),
            advice=[Advice(code="exact_percentile", message="Static advice.")],
        )
        .model_dump_json()
        .encode()
    )


def test_fluent_query_uses_existing_transport_and_result(monkeypatch, result_fixture):
    calls = []
    expected = result_fixture([("agent", "TEXT"), ("prompts", "INT8")], [["codex", 2]])

    def invoke(command, payload, **bounds):
        calls.append((command, orjson.loads(payload), bounds))
        return response(expected)

    monkeypatch.setattr("mash.insights.source.invoke", invoke)
    cancelled = threading.Event()
    with connect(executable="custom mash", config="custom.toml", nodes=["laptop"]) as s:
        builder = (
            s.query()
            .measure("prompts")
            .group_by("agent", "machine")
            .between("2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z")
            .order_by("prompts", descending=True)
            .limit(10)
        )
        result = builder.run(
            limits=Limits(max_rows=10, max_bytes=2048, timeout_ms=1234),
            cancel_event=cancelled,
        )
    assert isinstance(result, QueryResult)
    assert isinstance(result, BuilderResult)
    assert result.model_dump() == expected.model_dump()
    assert QueryResult.model_validate_json(result.model_dump_json()) == expected
    assert result.metadata.timing_ms.database == 20.0
    assert result.metadata.advice[0].code == "exact_percentile"
    assert result.to_csv() == "agent,prompts\r\ncodex,2\r\n"
    assert result.chart(kind="bar", x="agent", y="prompts").to_dict()
    assert len(calls) == 1
    command, payload, bounds = calls[0]
    assert command == [
        "custom mash",
        "--config",
        "custom.toml",
        "query",
        "--insights-request",
    ]
    query = BuilderQueryRequest.model_validate(payload)
    assert query.operation == "builder_query" and query.chart is None
    assert query.request.nodes == ["laptop"]
    assert query.request.selection is not None
    assert query.request.selection.start == 1793491200000
    assert query.request.selection.end == 1796083200000
    assert query.request.measures[0].name == "prompts"
    assert query.request.group_by == ["agent", "machine"]
    assert query.request.order_by[0].direction == "desc"
    assert query.request.limit == 10
    assert bounds["maximum"] == 2048 and bounds["cancel_event"] is cancelled
    assert builder.request.limits == Limits()


def test_builder_copies_state_and_intersects_scope():
    predicate = Membership(op="in", field="role", values=["user"])
    with connect(
        nodes=["laptop"],
        scope=AnalysisScope(
            projects=("mash",),
            start="2026-11-01T00:00:00Z",
            end="2026-12-01T00:00:00Z",
        ),
        exclude_subagents=True,
    ) as session:
        original = session.query("messages").aggregate("count", alias="n")
        filtered = (
            original.where(predicate)
            .scope(AnalysisScope(projects=("mash", "other")))
            .between("2026-11-15T00:00:00Z", "2027-01-01T00:00:00Z")
        )
        predicate.values.append("assistant")
        copy = filtered.request
        assert copy.nodes is not None
        assert copy.selection is not None and copy.selection.projects is not None
        copy.nodes.append("other")
        copy.selection.projects.append("other")
    assert original.request.filter is None
    selected = filtered.request
    assert isinstance(selected.filter, Membership)
    assert selected.selection is not None
    assert selected.nodes == ["laptop"]
    assert selected.filter.values == ["user"]
    assert selected.selection.projects == ["mash"]
    assert selected.selection.start == 1794700800000
    assert selected.selection.end == 1796083200000
    assert selected.selection.exclude_subagents


def test_custom_aggregates_filters_buckets_and_ratios():
    base = connect().query("messages")
    query = (
        base.aggregate("count", alias="all_messages")
        .aggregate(
            "count",
            alias="assistant_messages",
            where=Comparison(op="eq", field="role", value="assistant"),
        )
        .aggregate("percentile", "dialogue_characters", alias="p90", percentile=0.9)
        .where(
            any_of(
                Contains(field="dialogue_text", value="%_'; $1", case_sensitive=True),
                negate(NullCheck(op="is_null", field="model_id")),
            )
        )
        .where(Comparison(op="gte", field="dialogue_characters", value=5))
        .time_bucket("created_at", "week", timezone="America/New_York", alias="week")
        .group_by("agent")
        .ratio("assistant_share", "assistant_messages", "all_messages", scale=100)
        .having(Comparison(op="gte", field="all_messages", value=10))
        .select("week", "agent", "all_messages", "assistant_share", "p90")
        .order_by("week")
        .order_by("p90", descending=True)
        .evidence("assistant_messages", limit=50)
    )
    spec = query.request
    payload = spec.model_dump()
    assert payload["aggregates"][1]["filter"]["value"] == "assistant"
    assert payload["aggregates"][2]["percentile"] == 0.9
    assert payload["filter"]["op"] == "and"
    assert payload["filter"]["filters"][0]["filters"][0]["value"] == "%_'; $1"
    assert payload["group_by"][0]["timezone"] == "America/New_York"
    assert payload["having"]["field"] == "all_messages"
    assert payload["calculations"][0]["expression"]["left"]["op"] == "divide"
    assert payload["calculations"][0]["expression"]["right"]["value"] == 100
    assert payload["evidence"]["measures"] == ["assistant_messages"]
    assert base.request.aggregates == []
    assert BuilderSpec.model_validate_json(spec.model_dump_json()) == spec


def test_catalog_inspection_and_server_chart(monkeypatch, result_fixture):
    calls = []
    cancelled = threading.Event()
    catalog = BuilderCatalog(
        version=1,
        grains=["messages"],
        fields=[],
        measures=[],
        aggregate_ops=["count"],
        filter_ops=["eq"],
        time_buckets=["day"],
        advice=[],
        examples=[
            Example(
                question="How many prompts?",
                request=connect().query().measure("prompts").request,
            )
        ],
    )

    def invoke(command, payload, **bounds):
        query = orjson.loads(payload)
        calls.append(query)
        if query["operation"] == "builder_catalog":
            return catalog.model_dump_json().encode()
        if query["operation"] == "builder_inspect":
            assert "request" not in query
            assert bounds["cancel_event"] is cancelled
            assert bounds["maximum"] == 1024 * 1024
            return orjson.dumps(
                {
                    "version": 1,
                    "grain": "messages",
                    "measures": [],
                    "advice": [],
                    "query": {"sql": "SELECT count(*) AS prompts FROM messages"},
                }
            )
        assert query["chart"]["type"] == "bar"
        return response(result_fixture([("prompts", "INT8")], [[1]]))

    monkeypatch.setattr("mash.insights.source.invoke", invoke)
    session = connect()
    assert session.builder_catalog() == catalog
    builder = session.query().measure("prompts").with_limits(Limits(max_bytes=1024))
    assert builder.inspect(cancel_event=cancelled).query.sql.startswith("SELECT")
    assert InspectRequest.model_validate(calls[1]).version == 1
    builder.run(chart=ChartSpec(type="bar", x="agent", y="prompts"))
    assert [call["operation"] for call in calls] == [
        "builder_catalog",
        "builder_inspect",
        "builder_query",
    ]


def test_builder_metadata_preserves_exact_values_and_stays_private(result_fixture):
    original = result_fixture(
        [("decimal", "NUMERIC"), ("large", "INT8"), ("missing", "TEXT")],
        [["9007199254740993.1250", "9007199254740993", None]],
    )
    envelope = TypeAdapter(BuilderResponse).validate_json(response(original))
    result = BuilderResult.from_response(envelope)
    metadata = result.metadata
    metadata.advice.clear()
    assert result.metadata.advice
    assert result.rows == original.rows
    assert result.model_dump() == original.model_dump()
    with pytest.raises(ValidationError):
        QueryResult.model_validate({**original.model_dump(), "timing_ms": {}})


def test_share_and_duration_bins_serialize_the_shared_contract():
    query = (
        connect()
        .query()
        .measure("sessions")
        .session(idle_minutes=1.25)
        .duration_bins("elapsed_minutes", [0, 5, 15, 30], alias="bin")
        .share("percentage", "sessions", scale=100)
        .order_by("bin_start")
    )
    payload = query.request.model_dump()
    assert payload["session"] == {"idle_minutes": 1.25}
    assert payload["group_by"] == [
        {
            "kind": "duration",
            "field": "elapsed_minutes",
            "boundaries": [0, 5, 15, 30],
            "alias": "bin",
        }
    ]
    assert payload["calculations"][0]["expression"]["left"]["right"] == {
        "op": "total",
        "name": "sessions",
    }


def test_full_response_budget_and_server_truncation_are_preserved(
    monkeypatch, result_fixture
):
    expected = result_fixture([("n", "INT8")], [[2]])
    expected.truncated = True

    def invoke(command, payload, **bounds):
        assert bounds["maximum"] == 1024
        return response(expected)

    monkeypatch.setattr("mash.insights.source.invoke", invoke)
    result = connect().query().measure("prompts").run(limits=Limits(max_bytes=1024))
    assert result.truncated and result.rows == [[2]]


def test_builder_preserves_service_errors(monkeypatch):
    def reject(*args, **kwargs):
        raise AnalyticsError("usage", "Measures require different row grains.")

    monkeypatch.setattr("mash.insights.source.invoke", reject)
    with pytest.raises(AnalyticsError, match="different row grains") as error:
        connect().query().measure("prompts", "tool_calls").run()
    assert error.value.code == "usage"


def test_closed_or_cancelled_builder_does_not_launch(tmp_path):
    session = connect(executable=str(tmp_path / "must-not-launch"))
    builder = session.query().measure("prompts")
    cancelled = threading.Event()
    cancelled.set()
    with pytest.raises(AnalyticsError, match="cancel"):
        builder.run(cancel_event=cancelled)
    session.close()
    for action in (
        session.query,
        session.builder_catalog,
        builder.inspect,
        builder.run,
    ):
        with pytest.raises(AnalyticsError, match="closed"):
            action()


@pytest.mark.parametrize("operation", ["run", "inspect", "catalog"])
def test_incompatible_builder_response_is_typed(monkeypatch, operation):
    monkeypatch.setattr("mash.insights.source.invoke", lambda *a, **k: b"{}")
    session = connect()
    builder = session.query().measure("prompts")
    call = (
        session.builder_catalog
        if operation == "catalog"
        else getattr(builder, operation)
    )
    with pytest.raises(AnalyticsError) as error:
        call()
    assert error.value.code == "invalid_response"

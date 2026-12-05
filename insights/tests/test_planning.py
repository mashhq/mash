import threading

import pytest

from mash.insights import AnalyticsError, connect
from mash.insights.__main__ import REQUEST, execute
from mash.insights.engine import Engine
from mash.insights.models import ALL_TABLES, ReadPlan, SnapshotScope
from mash.insights.planning import plan_query
from mash.insights.reports.models import (
    Definition,
    RefreshReport,
    ReportInspectRequest,
    ReportRequest,
)
from mash.insights.reports.service import execute as execute_report
from mash.insights.reports.service import inspect as inspect_report
from mash.insights.reports.store import ReportStore
from mash.insights.result import QueryResult
from mash.insights.source import read_snapshot


def partial(snapshot, tables):
    return snapshot.model_copy(
        update={
            "loaded_tables": sorted(tables),
            **{name: [] for name in ALL_TABLES - set(tables)},
        },
        deep=True,
    )


@pytest.mark.parametrize(
    ("sql", "tables"),
    [
        ("SELECT 1", {"sources"}),
        ('SELECT * FROM main."CHATS"', {"sources", "chats"}),
        (
            "WITH chats AS (SELECT * FROM messages) SELECT * FROM chats",
            {"sources", "messages"},
        ),
        (
            "SELECT c.*, m.content FROM chats c JOIN messages m "
            "ON c.id=m.chat_id AND c.source_id=m.source_id",
            {"sources", "messages", "chats"},
        ),
        (
            "SELECT 'messages' AS text FROM chats /* evidence */",
            {"sources", "chats"},
        ),
        ("SELECT * FROM query_table('chats')", {"sources", "chats"}),
        ("SELECT * FROM query('SELECT * FROM memories')", {"sources", "memories"}),
    ],
)
def test_parser_tracks_actual_tables(sql, tables):
    assert set(plan_query(sql, {}).tables) == tables


@pytest.mark.parametrize("value", [None, True, False, 2**63 - 1, -3, 0.125, "';--\né"])
def test_parameter_binding_preserves_scalar_values(snapshot, value):
    plan = plan_query("SELECT $value AS v FROM chats", {"value": value})
    assert plan.tables == ["chats", "sources"]
    with connect(snapshot=snapshot) as session:
        result = session.sql("SELECT $value AS v", {"value": value})
    expected = str(value) if value == 2**63 - 1 else value
    assert result.rows == [[expected]]


def test_nested_query_parameter_dependency():
    plan = plan_query("SELECT * FROM query($sql)", {"sql": "SELECT * FROM evidence"})
    assert plan.tables == ["evidence", "sources"]


@pytest.mark.parametrize(
    ("sql", "parameters"),
    [
        ("DELETE FROM chats", {}),
        ("SELECT 1; SELECT 2", {}),
        ("SELECT * FROM read_csv('/etc/passwd')", {}),
        ("SELECT * FROM read_parquet('https://example.com/a')", {}),
        ("SELECT * FROM query($sql)", {"sql": "DELETE FROM chats"}),
        ("SELECT * FROM query_table($table)", {"table": "nonexistent"}),
        ("SELECT * FROM unknown_schema.chats", {}),
        ("SELECT missing FROM chats", {}),
        ("SELECT no_such_function(1)", {}),
        ("SELECT $missing", {}),
        ("SELECT 1", {"extra": 1}),
    ],
)
def test_invalid_sql_fails_before_source_loading(monkeypatch, sql, parameters):
    def forbidden(*args, **kwargs):
        pytest.fail("Invalid SQL reached the canonical reader")

    monkeypatch.setattr("mash.insights.sdk.read_snapshot", forbidden)
    with connect() as session, pytest.raises(AnalyticsError):
        session.sql(sql, parameters)


def test_lazy_tables_reuse_and_expand_at_same_source_revision(snapshot, monkeypatch):
    plans = []

    def read(*args, plan, **kwargs):
        plans.append(plan)
        return partial(snapshot, plan.tables)

    monkeypatch.setattr("mash.insights.sdk.read_snapshot", read)
    with connect() as session:
        assert session.sql("SELECT count(*) FROM chats").rows == [[2]]
        assert session.sql("SELECT count(*) FROM chats").rows == [[2]]
        assert len(plans) == 1
        assert session.sql("SELECT count(*) FROM messages").rows == [[1]]
        assert session.sql("SELECT count(*) FROM chats").rows == [[2]]
    assert [plan.tables for plan in plans] == [
        ["chats", "sources"],
        ["chats", "messages", "sources"],
    ]


@pytest.mark.parametrize("change", ["revision", "record_revision", "coverage", "node"])
def test_expansion_rejects_changed_sources(snapshot, monkeypatch, change):
    def read(*args, plan, **kwargs):
        return partial(snapshot, plan.tables)

    monkeypatch.setattr("mash.insights.sdk.read_snapshot", read)
    with connect() as session:
        assert session.sql("SELECT count(*) FROM chats").rows == [[2]]
        setattr(snapshot.sources[0], change, 4 if change == "revision" else "changed")
        with pytest.raises(AnalyticsError) as error:
            session.sql("SELECT count(*) FROM messages")
        assert error.value.code == "source_changed"
        assert session.sql("SELECT count(*) FROM chats").rows == [[2]]


def test_explicit_partial_snapshot_cannot_return_unloaded_table_as_empty(snapshot):
    with connect(snapshot=partial(snapshot, ["sources", "chats"])) as session:
        assert session.sql("SELECT count(*) FROM chats").rows == [[2]]
        with pytest.raises(AnalyticsError) as error:
            session.sql("SELECT count(*) FROM messages")
        assert error.value.code == "unloaded_table"
        with pytest.raises(AnalyticsError):
            session.preview_analysis()


def test_failed_engine_expansion_preserves_previously_loaded_tables(
    snapshot, monkeypatch
):
    plans = []

    def read(*args, plan, **kwargs):
        plans.append(plan)
        return partial(snapshot, plan.tables)

    def engine(snapshot, **kwargs):
        if "messages" in snapshot.available_tables():
            raise AnalyticsError("cancelled", "Expansion interrupted.")
        return Engine(snapshot, **kwargs)

    monkeypatch.setattr("mash.insights.sdk.read_snapshot", read)
    monkeypatch.setattr("mash.insights.sdk.Engine", engine)
    with connect() as session:
        assert session.sql("SELECT count(*) FROM chats").rows == [[2]]
        with pytest.raises(AnalyticsError, match="Expansion"):
            session.sql("SELECT count(*) FROM messages")
        assert session.sql("SELECT count(*) FROM chats").rows == [[2]]
        assert len(plans) == 2
        monkeypatch.setattr("mash.insights.sdk.Engine", Engine)
        assert session.sql("SELECT count(*) FROM messages").rows == [[1]]


def test_partial_manifest_cannot_hide_data(snapshot):
    snapshot.loaded_tables = ["sources", "chats"]
    with pytest.raises(AnalyticsError, match="manifest"):
        connect(snapshot=snapshot)


def test_failed_initial_engine_load_does_not_pin_sources(snapshot, monkeypatch):
    def read(*args, plan, **kwargs):
        return partial(snapshot, plan.tables)

    def interrupted(*args, **kwargs):
        raise AnalyticsError("cancelled", "Initial load interrupted.")

    monkeypatch.setattr("mash.insights.sdk.read_snapshot", read)
    monkeypatch.setattr("mash.insights.sdk.Engine", interrupted)
    with connect() as session:
        with pytest.raises(AnalyticsError, match="Initial load"):
            session.sql("SELECT count(*) FROM chats")
        snapshot.sources[0].revision += 1
        monkeypatch.setattr("mash.insights.sdk.Engine", Engine)
        assert session.sql("SELECT count(*) FROM chats").rows == [[2]]


def test_partial_references_retain_identity_validation(snapshot):
    selected = partial(snapshot, ["sources", "messages"])
    selected.messages[0].chat_id = ""
    with pytest.raises(AnalyticsError, match="identity"):
        connect(snapshot=selected)


def test_supplied_snapshot_source_records_are_immutable(snapshot):
    with connect(snapshot=snapshot) as session:
        snapshot.sources[0].revision += 1
        result = session.sql("SELECT count(*) FROM chats")
    assert result.rows == [[2]]
    assert result.provenance.sources[0].revision == 3


def test_analysis_expands_lazy_snapshot_before_preparation(snapshot, monkeypatch):
    plans = []

    def read(*args, plan, **kwargs):
        plans.append(plan)
        return partial(snapshot, plan.tables)

    def run(request, **kwargs):
        assert request.snapshot.available_tables() == ALL_TABLES
        assert request.snapshot.messages
        raise AnalyticsError("test_prepared", "Analysis received all tables.")

    monkeypatch.setattr("mash.insights.sdk.read_snapshot", read)
    monkeypatch.setattr("mash.insights.sdk.runtime.run", run)
    with connect() as session:
        session.sql("SELECT count(*) FROM chats")
        with pytest.raises(AnalyticsError) as error:
            session.preview_analysis()
        assert error.value.code == "test_prepared"
    assert set(plans[-1].tables) == ALL_TABLES


def test_partial_source_plan_roundtrip_and_manifest_validation(snapshot, monkeypatch):
    plan = ReadPlan(tables=["chats"], selection=SnapshotScope(projects=["mash"]))
    selected = partial(snapshot, plan.tables)
    selected.scope = plan.selection
    commands = []

    def invoke(command, payload, **kwargs):
        commands.append(command)
        assert ReadPlan.model_validate_json(payload) == plan
        return selected.model_dump_json().encode()

    monkeypatch.setattr("mash.insights.analysis.runtime.invoke", invoke)
    assert read_snapshot("mash", None, plan=plan) == selected
    assert commands == [["mash", "query", "--analytics-plan"]]
    selected.loaded_tables = ["sources"]
    with pytest.raises(AnalyticsError, match="manifest"):
        read_snapshot("mash", None, plan=plan)


def test_plan_process_contract_needs_no_snapshot():
    request = REQUEST.validate_python(
        {
            "operation": "plan",
            "sql": "SELECT * FROM chats WHERE agent=$agent",
            "parameters": {"agent": "codex"},
            "selection": {"projects": ["mash"]},
        }
    )
    response = execute(request)
    assert response["ok"]
    assert response["result"]["tables"] == ["chats", "sources"]
    assert response["result"]["selection"]["projects"] == ["mash"]


def test_cancelled_plan_does_not_read_source():
    cancelled = threading.Event()
    cancelled.set()
    with pytest.raises(AnalyticsError) as error:
        plan_query("SELECT * FROM chats", {}, cancel_event=cancelled)
    assert error.value.code == "cancelled"


def test_saved_report_plan_and_refresh_share_partial_scope(snapshot, tmp_path):
    scope = SnapshotScope(projects=["mash"])
    report = ReportStore(tmp_path).save(
        Definition(
            name="Chats",
            sql="SELECT count(*) FROM chats WHERE agent=$agent",
            parameters={"agent": "codex"},
            selection=scope,
        )
    )
    refresh = RefreshReport(
        action="refresh", id=report.id, expected_revision=report.revision
    )
    inspected = inspect_report(
        ReportInspectRequest(operation="report_inspect", request=refresh), tmp_path
    )
    assert inspected.resolved_plan == ReadPlan(tables=["chats"], selection=scope)
    selected = partial(snapshot, ["sources", "chats"])
    selected.scope = scope
    result = execute_report(
        ReportRequest(
            operation="report",
            request=refresh,
            snapshot=selected,
            resolved_revision=inspected.resolved_revision,
        ),
        tmp_path,
    )
    query_result = result.reports[0].result
    assert isinstance(query_result, QueryResult)
    assert query_result.rows == [[1]]

from concurrent.futures import ThreadPoolExecutor
from datetime import date, datetime, timedelta
from threading import Barrier

import orjson
import pytest
from pydantic import ValidationError

from mash.insights.errors import AnalyticsError
from mash.insights.models import QueryScope
from mash.insights.reports.models import (
    Definition,
    FixedPeriod,
    RefreshReport,
    ReportInspectRequest,
    ReportRequest,
    RollingPeriod,
)
from mash.insights.reports.service import bound_parameters, execute, inspect
from mash.insights.reports.store import ReportStore
from mash.insights.result import QueryResult


def definition(**changes):
    return Definition(
        name="Messages", sql="SELECT count(*) AS messages FROM messages", **changes
    )


def request(dataset, **action):
    return ReportRequest.model_validate_json(
        orjson.dumps(
            {
                "operation": "report",
                "dataset": dataset.model_dump(),
                "request": action,
            }
        )
    )


def test_report_lifecycle_and_revision_conflicts(tmp_path, dataset, result_fixture):
    store = ReportStore(tmp_path)
    report = store.save(definition())
    assert store.list() == [report]
    result = result_fixture([("messages", "BIGINT")], [[1]])
    cached = store.complete_refresh(report.id, report.revision, result)
    assert cached.revision == report.revision
    assert isinstance(cached.result, QueryResult)
    assert cached.result.rows == [[1]]
    assert not cached.needs_refresh
    updated = store.save(
        definition(), report_id=report.id, expected_revision=report.revision
    )
    with pytest.raises(AnalyticsError, match="changed"):
        store.save(definition(), report_id=report.id, expected_revision=report.revision)
    duplicate = store.duplicate(report.id, updated.revision, "Second copy")
    assert duplicate.id != report.id
    assert duplicate.result is None
    assert duplicate.definition.name == "Second copy"
    store.delete(duplicate.id, duplicate.revision)
    assert len(store.list()) == 1


def test_results_stay_in_memory_and_deleted_report_cannot_be_refreshed(
    tmp_path, dataset, result_fixture
):
    store = ReportStore(tmp_path)
    report = store.save(Definition(name="Dialogue", sql="SELECT content FROM messages"))
    result = result_fixture([("content", "VARCHAR")], [["Hello"]])
    refreshed = store.complete_refresh(report.id, report.revision, result)
    assert isinstance(refreshed.result, QueryResult)
    assert refreshed.result.rows == [["Hello"]]
    reopened = store.get(report.id)
    assert reopened.needs_refresh and reopened.result is None
    assert "Hello" not in (tmp_path / f"{report.id}.json").read_text()
    store.delete(report.id, report.revision)
    with pytest.raises(AnalyticsError, match="no longer exists"):
        store.complete_refresh(report.id, report.revision, result)


def test_concurrent_edits_have_one_winner(tmp_path):
    report = ReportStore(tmp_path).save(definition())
    barrier = Barrier(2)

    def update(name):
        store = ReportStore(tmp_path)
        barrier.wait()
        try:
            store.save(
                Definition(name=name, sql="SELECT 1"),
                report_id=report.id,
                expected_revision=report.revision,
            )
            return "saved"
        except AnalyticsError as error:
            return error.code

    with ThreadPoolExecutor(max_workers=2) as pool:
        outcomes = list(pool.map(update, ["First", "Second"]))
    assert sorted(outcomes) == ["report_conflict", "saved"]


def test_failed_replace_preserves_previous_report(tmp_path, monkeypatch):
    store = ReportStore(tmp_path)
    report = store.save(definition())
    path = tmp_path / f"{report.id}.json"
    before = path.read_bytes()

    def fail_replace(*args):
        raise OSError("simulated interruption before replace")

    monkeypatch.setattr("mash.insights.reports.store.os.replace", fail_replace)
    with pytest.raises(OSError):
        store.save(definition(), report_id=report.id, expected_revision=report.revision)
    assert path.read_bytes() == before
    assert not list(tmp_path.glob(".report-*"))


def test_unsafe_ids_and_unsupported_files_are_rejected(tmp_path):
    store = ReportStore(tmp_path)
    with pytest.raises(AnalyticsError, match="identifier"):
        store.get("../../outside")
    report_id = "a" * 32
    path = tmp_path / f"{report_id}.json"
    path.write_text('{"format_version":99}')
    with pytest.raises(AnalyticsError, match="unsupported"):
        store.get(report_id)
    path.unlink()
    path.symlink_to(tmp_path / "other")
    with pytest.raises(AnalyticsError, match="symbolic link"):
        store.get(report_id)


def test_legacy_report_requires_conversion_and_is_untouched(tmp_path):
    store = ReportStore(tmp_path)
    saved = store.save(definition())
    assert saved.format_version == 2
    path = tmp_path / f"{saved.id}.json"
    legacy = orjson.loads(path.read_bytes())
    legacy["format_version"] = 1
    legacy["definition"].pop("nodes")
    legacy["definition"]["scope"] = "local"
    original = orjson.dumps(legacy)
    path.write_bytes(original)
    with pytest.raises(AnalyticsError, match="format is unsupported"):
        store.get(saved.id)
    assert path.read_bytes() == original


def test_fixed_and_rolling_periods_respect_dst():
    fixed = definition(
        period=FixedPeriod(start=date(2025, 3, 30), end=date(2025, 3, 31)),
        time_zone="Europe/Berlin",
    )
    parameters = bound_parameters(fixed)
    assert isinstance(parameters["from"], str)
    assert isinstance(parameters["to"], str)
    start = datetime.fromisoformat(parameters["from"])
    end = datetime.fromisoformat(parameters["to"])
    assert end - start == timedelta(hours=23)
    rolling = definition(period=RollingPeriod(days=1), time_zone="Europe/Berlin")
    assert (
        bound_parameters(rolling, datetime.fromisoformat("2025-03-30T12:00:00+00:00"))
        == parameters
    )
    with pytest.raises(ValueError, match="time zone"):
        bound_parameters(rolling, datetime(2025, 3, 30))
    with pytest.raises(ValidationError):
        definition(time_zone="Missing/Zone")


def prepared_refresh(directory, saved, result_fixture, rows, *, action=None):
    action = action or RefreshReport(
        action="refresh", id=saved.id, expected_revision=saved.revision
    )
    inspected = inspect(
        ReportInspectRequest(operation="report_inspect", request=action), directory
    )
    query = inspected.resolved_query
    assert query is not None
    result = result_fixture(
        [("messages", "BIGINT")], rows, sql=query.sql, parameters=query.parameters
    )
    result.provenance.scope = query.selection
    return ReportRequest(
        operation="report",
        request=action,
        query_result=result,
        resolved_query=query,
        resolved_revision=inspected.resolved_revision,
    )


def test_service_refresh_and_reopen_use_supplied_result(
    tmp_path, dataset, result_fixture
):
    saved = execute(
        request(dataset, action="save", definition=definition().model_dump()), tmp_path
    ).reports[0]
    refreshed = execute(
        prepared_refresh(tmp_path, saved, result_fixture, [[1]]), tmp_path
    ).reports[0]
    assert isinstance(refreshed.result, QueryResult)
    assert refreshed.result.rows == [[1]]
    assert refreshed.result.provenance.source_revision == dataset.source_revision
    reopened = execute(request(dataset, action="get", id=saved.id), tmp_path).reports[0]
    assert reopened.result is None and reopened.needs_refresh
    assert reopened.definition == refreshed.definition
    deleted = execute(
        request(
            dataset, action="delete", id=saved.id, expected_revision=reopened.revision
        ),
        tmp_path,
    )
    assert deleted.deleted == saved.id


def test_scoped_report_refresh_keeps_selection(tmp_path, result_fixture):
    scope = QueryScope(sources=["server"])
    saved = ReportStore(tmp_path).save(definition(selection=scope, nodes=["server"]))
    payload = prepared_refresh(tmp_path, saved, result_fixture, [[0]])
    assert payload.resolved_query.nodes == ["server"]
    refreshed = execute(payload, tmp_path).reports[0]
    assert isinstance(refreshed.result, QueryResult)
    assert refreshed.result.rows == [[0]]
    assert refreshed.result.provenance.scope == scope
    assert ReportStore(tmp_path).get(saved.id).definition.selection == scope


@pytest.mark.parametrize("field", ["sql", "parameters", "scope"])
def test_saved_report_rejects_mismatched_service_result(
    tmp_path, result_fixture, field
):
    saved = ReportStore(tmp_path).save(definition())
    payload = prepared_refresh(tmp_path, saved, result_fixture, [[1]])
    replacement = {
        "sql": "SELECT secret",
        "parameters": {"unexpected": True},
        "scope": QueryScope(sources=["elsewhere"]),
    }
    setattr(payload.query_result.provenance, field, replacement[field])
    with pytest.raises(AnalyticsError, match="does not match"):
        execute(payload, tmp_path)


def test_refresh_checks_revision_after_service_work(tmp_path, result_fixture):
    store = ReportStore(tmp_path)
    saved = store.save(definition())
    payload = prepared_refresh(tmp_path, saved, result_fixture, [[1]])
    store.save(definition(), report_id=saved.id, expected_revision=saved.revision)
    with pytest.raises(AnalyticsError, match="changed"):
        execute(payload, tmp_path)


def test_fixed_period_round_trip_and_on_open_refresh(tmp_path, result_fixture):
    from mash.insights.reports.models import GetReport

    specification = Definition(
        name="January",
        sql=(
            "SELECT count(*) AS count FROM messages "
            "WHERE created_at >= $from AND created_at < $to"
        ),
        period=FixedPeriod(start=date(2025, 1, 1), end=date(2025, 2, 1)),
        refresh="on_open",
    )
    saved = ReportStore(tmp_path).save(specification)
    payload = prepared_refresh(
        tmp_path,
        saved,
        result_fixture,
        [[1]],
        action=GetReport(action="get", id=saved.id),
    )
    assert payload.resolved_query.parameters == bound_parameters(specification)
    opened = execute(payload, tmp_path).reports[0]
    assert isinstance(opened.result, QueryResult)
    assert opened.result.rows == [[1]]
    assert opened.definition.period == specification.period


def test_sql_refresh_requires_service_result(tmp_path, dataset):
    saved = ReportStore(tmp_path).save(definition())
    with pytest.raises(AnalyticsError) as error:
        execute(
            request(
                dataset, action="refresh", id=saved.id, expected_revision=saved.revision
            ),
            tmp_path,
        )
    assert error.value.code == "query_required"

from concurrent.futures import ThreadPoolExecutor
from datetime import date, datetime, timedelta
from threading import Barrier

import orjson
import pytest
from pydantic import ValidationError

from mash.insights import connect
from mash.insights.errors import AnalyticsError
from mash.insights.models import SnapshotScope
from mash.insights.reports.models import (
    Definition,
    FixedPeriod,
    ReportRequest,
    RollingPeriod,
)
from mash.insights.reports.service import bound_parameters, execute
from mash.insights.reports.store import ReportStore
from mash.insights.result import QueryResult


def definition(**changes):
    return Definition(
        name="Messages", sql="SELECT count(*) AS messages FROM messages", **changes
    )


def request(snapshot, **action):
    return ReportRequest.model_validate_json(
        orjson.dumps(
            {
                "operation": "report",
                "snapshot": snapshot.model_dump(),
                "request": action,
            }
        )
    )


def test_report_lifecycle_and_revision_conflicts(tmp_path, snapshot):
    store = ReportStore(tmp_path)
    report = store.save(definition())
    assert store.list() == [report]
    with connect(snapshot=snapshot) as session:
        assert report.definition.sql is not None
        result = session.sql(report.definition.sql)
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
    tmp_path, snapshot
):
    store = ReportStore(tmp_path)
    report = store.save(Definition(name="Dialogue", sql="SELECT content FROM messages"))
    with connect(snapshot=snapshot) as session:
        assert report.definition.sql is not None
        result = session.sql(report.definition.sql)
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
    path.write_text('{"format_version":2}')
    with pytest.raises(AnalyticsError, match="unsupported"):
        store.get(report_id)
    path.unlink()
    path.symlink_to(tmp_path / "other")
    with pytest.raises(AnalyticsError, match="symbolic link"):
        store.get(report_id)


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


def test_service_refresh_and_reopen_use_real_duckdb(tmp_path, snapshot):
    saved = execute(
        request(snapshot, action="save", definition=definition().model_dump()), tmp_path
    ).reports[0]
    refreshed = execute(
        request(
            snapshot, action="refresh", id=saved.id, expected_revision=saved.revision
        ),
        tmp_path,
    ).reports[0]
    assert isinstance(refreshed.result, QueryResult)
    assert refreshed.result.rows == [[1]]
    assert refreshed.result.provenance.snapshot_id == snapshot.snapshot_id
    reopened = execute(request(snapshot, action="get", id=saved.id), tmp_path).reports[
        0
    ]
    assert reopened.result is None and reopened.needs_refresh
    assert reopened.definition == refreshed.definition
    deleted = execute(
        request(
            snapshot, action="delete", id=saved.id, expected_revision=reopened.revision
        ),
        tmp_path,
    )
    assert deleted.deleted == saved.id


def test_scoped_report_refresh_keeps_selection(tmp_path, snapshot):
    scope = SnapshotScope(sources=["server"])
    saved = execute(
        request(
            snapshot, action="save", definition=definition(selection=scope).model_dump()
        ),
        tmp_path,
    ).reports[0]
    refreshed = execute(
        request(
            snapshot, action="refresh", id=saved.id, expected_revision=saved.revision
        ),
        tmp_path,
    ).reports[0]
    assert isinstance(refreshed.result, QueryResult)
    assert refreshed.result.rows == [[0]]
    assert refreshed.result.provenance.scope == scope
    assert ReportStore(tmp_path).get(saved.id).definition.selection == scope


def test_saved_report_rejects_session_scope_mismatch(tmp_path, snapshot):
    from mash.insights import AnalysisScope
    from mash.insights.reports import refresh_report

    store = ReportStore(tmp_path)
    report = store.save(definition())
    with connect(
        snapshot=snapshot, scope=AnalysisScope(sources=("server",))
    ) as session:
        with pytest.raises(AnalyticsError, match="saved report's history selection"):
            refresh_report(store, report, session)


def test_fixed_period_round_trip_and_on_open_refresh(tmp_path, snapshot):
    specification = Definition(
        name="January",
        sql=(
            "SELECT count(*) AS count FROM messages "
            "WHERE created_at >= $from AND created_at < $to"
        ),
        period=FixedPeriod(start=date(2025, 1, 1), end=date(2025, 2, 1)),
        refresh="on_open",
    )
    saved = execute(
        request(
            snapshot, action="save", definition=specification.model_dump(mode="json")
        ),
        tmp_path,
    ).reports[0]
    opened = execute(request(snapshot, action="get", id=saved.id), tmp_path).reports[0]
    assert isinstance(opened.result, QueryResult)
    assert opened.result.rows == [[1]]
    assert opened.definition.period == specification.period

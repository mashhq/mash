from concurrent.futures import ThreadPoolExecutor
from datetime import date
from threading import Barrier

import orjson
import pytest

from mash.insights.__main__ import respond
from mash.insights.errors import AnalyticsError
from mash.insights.reports.document_models import Definition
from mash.insights.reports.document_store import DocumentStore
from mash.insights.reports.models import Definition as ChartDefinition
from mash.insights.reports.store import ReportStore


def definition(name="Your month"):
    return Definition(name=name, time_zone="UTC")


def test_definitions_round_trip_without_changing_saved_charts(tmp_path):
    charts = ReportStore(tmp_path)
    chart = charts.save(ChartDefinition(name="Activity", sql="SELECT 1"))
    documents = DocumentStore(tmp_path)
    report = documents.save(definition())
    assert documents.get(report.id) == report
    assert documents.list() == [report]
    assert charts.list() == [chart]
    revised = documents.save(
        definition("Retrospective"),
        identifier=report.id,
        expected_revision=1,
    )
    assert revised.revision == 2
    assert revised.created_at == report.created_at
    assert documents.get(report.id).definition.name == "Retrospective"
    with pytest.raises(AnalyticsError, match="changed"):
        documents.delete(report.id, 1)
    copy = documents.duplicate(report.id, 2, "Copy")
    assert copy.id != report.id
    assert copy.revision == 1
    documents.delete(report.id, 2)
    assert documents.list() == [copy]
    assert charts.get(chart.id) == chart


def test_concurrent_edit_keeps_exactly_one_revision(tmp_path):
    report = DocumentStore(tmp_path).save(definition())
    barrier = Barrier(2)

    def edit(name):
        store = DocumentStore(tmp_path)
        barrier.wait()
        try:
            store.save(definition(name), identifier=report.id, expected_revision=1)
            return "saved"
        except AnalyticsError as error:
            return error.code

    with ThreadPoolExecutor(max_workers=2) as pool:
        results = list(pool.map(edit, ["First", "Second"]))
    assert sorted(results) == ["report_conflict", "saved"]
    assert DocumentStore(tmp_path).get(report.id).revision == 2


def test_invalid_identity_symlinks_and_corrupt_files_are_refused(tmp_path):
    store = DocumentStore(tmp_path)
    with pytest.raises(AnalyticsError, match="identifier"):
        store.get("../../outside")
    report = store.save(definition())
    path = store.directory / f"{report.id}.json"
    raw = path.read_bytes()
    path.write_bytes(b"not json")
    with pytest.raises(AnalyticsError, match="format"):
        store.get(report.id)
    path.unlink()
    target = tmp_path / "other.json"
    target.write_bytes(raw)
    path.symlink_to(target)
    with pytest.raises(AnalyticsError, match="symbolic link"):
        store.get(report.id)
    assert target.read_bytes() == raw


def test_document_protocol_saves_and_lists_definitions_without_a_dataset(tmp_path):
    save = {
        "operation": "document",
        "request": {
            "action": "save",
            "definition": definition().model_dump(mode="json"),
        },
    }
    response = orjson.loads(respond(orjson.dumps(save), tmp_path))
    assert response["ok"]
    report = response["result"]["reports"][0]
    listed = orjson.loads(
        respond(
            b'{"operation":"document","request":{"action":"list"}}',
            tmp_path,
        )
    )
    assert listed["result"]["reports"] == [report]
    assert not list((tmp_path / "documents").glob("*.facts.json"))
    absent = orjson.loads(respond(orjson.dumps(save)))
    assert absent["error"]["code"] == "reports_unavailable"


def test_protocol_refuses_unversioned_overwrite_and_unknown_fields(tmp_path):
    for fields in [{"id": "a" * 32}, {"unknown": True}]:
        request = {
            "operation": "document",
            "request": {
                "action": "save",
                "definition": definition().model_dump(mode="json"),
                **fields,
            },
        }
        response = orjson.loads(respond(orjson.dumps(request), tmp_path))
        assert response["error"]["code"] == "invalid_request"
    assert not (tmp_path / "documents").exists()


def test_preparation_binds_revision_and_calendar_period_without_generation(tmp_path):
    from mash.insights.reports.document_scope import CalendarMonth
    from mash.insights.reports.document_service import (
        DocumentRequest,
        PrepareDocument,
        execute,
    )

    store = DocumentStore(tmp_path)
    original = definition().model_copy(
        update={
            "period": CalendarMonth(month=date(2026, 11, 1)),
        }
    )
    saved = store.save(original)

    def prepare(revision):
        return execute(
            DocumentRequest(
                operation="document",
                request=PrepareDocument(
                    action="prepare",
                    id=saved.id,
                    expected_revision=revision,
                ),
            ),
            tmp_path,
        ).prepared

    first = prepare(1)
    assert first is not None
    assert first.report.revision == 1
    assert first.period.start == "2026-11-01T00:00:00+00:00"
    assert first.period.end == "2026-12-01T00:00:00+00:00"
    store.save(
        original.model_copy(
            update={
                "name": "Renamed",
                "sections": list(reversed(original.sections)),
            }
        ),
        identifier=saved.id,
        expected_revision=1,
    )
    with pytest.raises(AnalyticsError, match="changed"):
        prepare(1)
    second = prepare(2)
    assert second is not None
    assert second.scope_key == first.scope_key
    assert second.report.definition.sections == list(reversed(original.sections))
    assert not (tmp_path / "reflections").exists()

"""Reading definitions preserves labels without replaying an old fit."""

from pathlib import Path
from typing import Never

import orjson
import pytest

from mash.insights.analysis.results import TopicResult
from mash.insights.errors import AnalyticsError
from mash.insights.reports.models import (
    GetReport,
    RefreshReport,
    ReportInspectRequest,
    ReportRequest,
    SavedReport,
)
from mash.insights.reports.service import execute, inspect
from mash.insights.reports.store import ReportStore


def forbid_execution(*_args: object, **_kwargs: object) -> Never:
    raise AssertionError("Reading a manual saved report must not execute analysis")


@pytest.mark.parametrize("algorithm", ["nmf", "lda"])
def test_manual_legacy_topic_report_reads_preserve_labels_without_refitting(
    tmp_path, monkeypatch, algorithm
):
    raw = (
        Path(__file__).parent / "fixtures" / f"legacy_python_{algorithm}_report.json"
    ).read_bytes()
    legacy = SavedReport.model_validate_json(raw)
    assert isinstance(legacy.result, TopicResult)
    original_result = legacy.result.model_dump(mode="json")
    for entry in (
        "mash.insights.reports.service.run",
        "mash.insights.reports.service.run_inline",
        "mash.insights.analysis.fit.topics",
        "mash.insights.analysis.runtime.embed",
        "mash.insights.sdk.Session.topics",
        "mash.insights.sdk.Session.clusters",
        "mash.insights.sdk.Session.sql",
    ):
        monkeypatch.setattr(entry, forbid_execution)

    store = ReportStore(tmp_path)
    saved = store.save(legacy.definition)
    returned = store.complete_refresh(saved.id, saved.revision, legacy.result)
    assert isinstance(returned.result, TopicResult)
    assert returned.result.model_dump(mode="json") == original_result
    assert not returned.needs_refresh
    path = tmp_path / f"{saved.id}.json"
    before = path.read_bytes()
    persisted = orjson.loads(before)
    # This is intentionally a definition store, not a cache of dialogue/results.
    assert "result" not in persisted and "needs_refresh" not in persisted
    labels = saved.definition.analysis_presentation.labels
    assert labels[0].signature == legacy.result.topics[0].signature
    assert labels[0].label == "My orchard work"

    action = GetReport(action="get", id=saved.id)
    inspected = inspect(
        ReportInspectRequest(operation="report_inspect", request=action), tmp_path
    )
    assert inspected.resolved_analysis is None
    assert inspected.resolved_revision is None
    assert inspected.resolved_query is None
    response = execute(ReportRequest(operation="report", request=action), tmp_path)
    for reopened in (
        ReportStore(tmp_path).get(saved.id),
        ReportStore(tmp_path).list()[0],
        inspected.reports[0],
        response.reports[0],
    ):
        assert reopened.definition == saved.definition
        assert reopened.definition.analysis_presentation.labels == labels
        assert reopened.revision == saved.revision
        assert reopened.result is None and reopened.needs_refresh
    assert legacy.result.model_dump(mode="json") == original_result
    assert path.read_bytes() == before


@pytest.mark.parametrize("algorithm", ["nmf", "lda"])
def test_retired_on_open_definitions_read_without_refitting(
    tmp_path, monkeypatch, algorithm, dataset
):
    legacy = SavedReport.model_validate_json(
        (
            Path(__file__).parent
            / "fixtures"
            / f"legacy_python_{algorithm}_report.json"
        ).read_bytes()
    )
    legacy.definition.refresh = "on_open"
    store = ReportStore(tmp_path)
    saved = store.save(legacy.definition)
    path = tmp_path / f"{saved.id}.json"
    before = path.read_bytes()
    action = GetReport(action="get", id=saved.id)
    monkeypatch.setattr("mash.insights.reports.service.run", forbid_execution)
    inspected = inspect(
        ReportInspectRequest(operation="report_inspect", request=action), tmp_path
    )
    assert inspected.resolved_analysis is None
    reopened = execute(
        ReportRequest(operation="report", request=action), tmp_path
    ).reports[0]
    assert reopened.definition == saved.definition
    assert reopened.needs_refresh and reopened.result is None
    refresh = RefreshReport(
        action="refresh", id=saved.id, expected_revision=saved.revision
    )
    inspected = inspect(
        ReportInspectRequest(operation="report_inspect", request=refresh), tmp_path
    )
    assert inspected.resolved_analysis == saved.definition.analysis
    with pytest.raises(AnalyticsError, match="retired"):
        execute(
            ReportRequest(
                operation="report",
                request=refresh,
                dataset=dataset,
                resolved_analysis=inspected.resolved_analysis,
                resolved_revision=inspected.resolved_revision,
            ),
            tmp_path,
        )
    assert path.read_bytes() == before

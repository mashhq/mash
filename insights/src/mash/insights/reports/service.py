"""Run saved reports through the same query engine as interactive analysis."""

import time as clock
from datetime import UTC, datetime, time, timedelta
from pathlib import Path
from zoneinfo import ZoneInfo

from ..analysis.models import AnalysisOptions, AnalysisRequest
from ..analysis.results import ClusterResult, TopicResult
from ..analysis.runtime import run
from ..analysis.worker import execute as run_inline
from ..chart import Chart
from ..errors import AnalyticsError
from ..models import Provenance, Scalar
from ..planning import plan_query
from ..sdk import Session, connect
from ..selection import select_snapshot
from .models import (
    Definition,
    DeleteReport,
    DuplicateReport,
    FixedPeriod,
    GetReport,
    ListReports,
    RefreshReport,
    ReportInspectRequest,
    ReportRequest,
    ReportResponse,
    SavedReport,
    SaveReport,
)
from .store import ReportStore


def bound_parameters(
    definition: Definition, now: datetime | None = None
) -> dict[str, Scalar]:
    """Resolve calendar dates to [from, to) in the report's chosen time zone.

    Rolling periods include today and the preceding days. The two boundaries
    are localized separately so daylight-saving transitions retain calendar days.
    """
    parameters = dict(definition.parameters)
    period = definition.period
    if period is None:
        return parameters
    zone = ZoneInfo(definition.time_zone)
    if isinstance(period, FixedPeriod):
        start, end = period.start, period.end
    else:
        instant = now or datetime.now(UTC)
        if instant.tzinfo is None:
            raise ValueError("Report refresh time must include a time zone.")
        end = instant.astimezone(zone).date() + timedelta(days=1)
        start = end - timedelta(days=period.days)
    parameters["from"] = datetime.combine(start, time.min, tzinfo=zone).isoformat()
    parameters["to"] = datetime.combine(end, time.min, tzinfo=zone).isoformat()
    return parameters


def refresh_report(
    store: ReportStore, report: SavedReport, session: Session
) -> SavedReport:
    options = resolve_analysis(report.definition)
    if options is not None:
        if options.action == "topics":
            analysis_result = session.topics(
                unit=options.unit,
                text=options.text,
                scope=options.selection,
                sample_size=options.sample_size,
                seed=options.seed,
                limits=options.limits,
                topic_count=options.topic_count,
                embeddings=options.embeddings,
                controls=options.controls,
                timeline=options.timeline,
            )
        else:
            analysis_result = session.clusters(
                unit=options.unit,
                text=options.text,
                scope=options.selection,
                sample_size=options.sample_size,
                seed=options.seed,
                limits=options.limits,
                group_count=options.group_count,
                embeddings=options.embeddings,
                controls=options.controls,
            )
        return store.complete_refresh(
            report.id,
            report.revision,
            analysis_result.with_presentation(report.definition.analysis_presentation),
        )
    assert report.definition.sql is not None
    result = session.sql(report.definition.sql, bound_parameters(report.definition))
    if (
        not isinstance(result.provenance, Provenance)
        or result.provenance.scope != report.definition.selection
    ):
        raise AnalyticsError(
            "scope_mismatch", "Connect using the saved report's history selection."
        )
    if report.definition.chart is not None:
        Chart(result, report.definition.chart)
        result.visualization = report.definition.chart
        result.attach_chart()
    return store.complete_refresh(report.id, report.revision, result)


def resolve_analysis(definition: Definition) -> AnalysisOptions | None:
    if definition.analysis is None:
        return None
    analysis = definition.analysis.model_copy(deep=True)
    if definition.period is not None:
        bounds = bound_parameters(definition)
        analysis.selection.start = datetime.fromisoformat(str(bounds["from"]))
        analysis.selection.end = datetime.fromisoformat(str(bounds["to"]))
    return analysis


def inspect(request: ReportInspectRequest, directory: Path) -> ReportResponse:
    store = ReportStore(directory)
    action = request.request
    if isinstance(action, ListReports):
        return ReportResponse(reports=store.list())
    if not isinstance(action, (GetReport, RefreshReport)):
        raise AnalyticsError("invalid_request", "Inspect accepts list, get or refresh.")
    report = store.get(action.id)
    if isinstance(action, RefreshReport):
        store.check_revision(report, action.expected_revision)
    refresh = (
        isinstance(action, RefreshReport) or report.definition.refresh == "on_open"
    )
    return ReportResponse(
        reports=[report],
        resolved_analysis=resolve_analysis(report.definition) if refresh else None,
        resolved_revision=report.revision if refresh else None,
        resolved_plan=(
            plan_query(
                report.definition.sql,
                bound_parameters(report.definition),
                selection=report.definition.selection,
            )
            if refresh and report.definition.sql is not None
            else None
        ),
    )


def refresh_analysis(
    store: ReportStore, report: SavedReport, request: ReportRequest, *, isolated: bool
) -> SavedReport:
    if request.snapshot is None:
        raise AnalyticsError(
            "snapshot_required", "Refreshing an analysis requires current silver."
        )
    options = request.resolved_analysis or resolve_analysis(report.definition)
    assert options is not None
    if request.resolved_analysis is not None:
        store.check_revision(report, request.resolved_revision)
        expected = report.definition.analysis
        assert expected is not None
        # The host may bind rolling calendar dates once before reading silver.
        candidate = options.model_copy(deep=True)
        if report.definition.period is not None:
            candidate.selection.start = expected.selection.start
            candidate.selection.end = expected.selection.end
        if candidate != expected:
            raise AnalyticsError(
                "report_conflict",
                "The resolved analysis differs from its saved definition.",
            )
    analysis_request = AnalysisRequest(
        operation="analysis",
        snapshot=request.snapshot,
        request=options,
        embedding_batch=request.embedding_batch,
    )
    result = (
        run(
            analysis_request,
            deadline=clock.monotonic() + options.limits.timeout_ms / 1000,
        )
        if isolated
        else run_inline(analysis_request)
    )
    assert isinstance(result, (TopicResult, ClusterResult))
    return store.complete_refresh(
        report.id,
        report.revision,
        result.with_presentation(report.definition.analysis_presentation),
    )


def execute(
    request: ReportRequest, directory: Path, *, isolated: bool = True
) -> ReportResponse:
    store = ReportStore(directory)
    action = request.request
    if isinstance(action, ListReports):
        return ReportResponse(reports=store.list())
    if isinstance(action, DeleteReport):
        store.delete(action.id, action.expected_revision)
        return ReportResponse(deleted=action.id)
    if isinstance(action, DuplicateReport):
        return ReportResponse(
            reports=[store.duplicate(action.id, action.expected_revision, action.name)]
        )
    if isinstance(action, SaveReport):
        report = store.save(
            action.definition,
            report_id=action.id,
            expected_revision=action.expected_revision,
        )
        return ReportResponse(reports=[report])
    report = store.get(action.id)
    if request.resolved_revision is not None:
        store.check_revision(report, request.resolved_revision)
    if isinstance(action, RefreshReport):
        store.check_revision(report, action.expected_revision)
    if isinstance(action, RefreshReport) or (
        isinstance(action, GetReport) and report.definition.refresh == "on_open"
    ):
        if report.definition.analysis is not None:
            return ReportResponse(
                reports=[refresh_analysis(store, report, request, isolated=isolated)]
            )
        if request.snapshot is None:
            raise AnalyticsError(
                "snapshot_required", "Refreshing a report requires current silver."
            )
        snapshot = request.snapshot
        if report.definition.selection is not None:
            snapshot = select_snapshot(snapshot, report.definition.selection)
        with connect(snapshot=snapshot) as session:
            report = refresh_report(store, report, session)
    return ReportResponse(reports=[report])

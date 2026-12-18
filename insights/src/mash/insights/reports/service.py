"""Run saved reports through the same query engine as interactive analysis."""

import time as clock
from datetime import UTC, datetime, time, timedelta
from pathlib import Path
from zoneinfo import ZoneInfo

from ..analysis.models import AnalysisOptions, AnalysisRequest
from ..analysis.results import ClusterResult, TopicResult
from ..analysis.runtime import run
from ..analysis.worker import execute as run_inline
from ..chart_validation import validate_hint
from ..errors import AnalyticsError
from ..models import Provenance, Query, Scalar
from ..sdk import Session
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
                time_zone=options.time_zone,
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
                time_zone=options.time_zone,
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
        validate_hint(result, report.definition.chart)
        result.visualization = report.definition.chart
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
    refresh = isinstance(action, RefreshReport) or refresh_on_open(report.definition)
    return ReportResponse(
        reports=[report],
        resolved_analysis=resolve_analysis(report.definition) if refresh else None,
        resolved_revision=report.revision if refresh else None,
        resolved_query=(
            Query(
                nodes=report.definition.nodes,
                sql=report.definition.sql,
                parameters=bound_parameters(report.definition),
                chart=report.definition.chart,
                selection=report.definition.selection,
            )
            if refresh and report.definition.sql is not None
            else None
        ),
    )


def refresh_on_open(definition: Definition) -> bool:
    """Reading a retired definition never attempts its old fit or rewrites it."""
    return definition.refresh == "on_open" and not (
        definition.analysis is not None
        and definition.analysis.uses_retired_topic_model()
    )


def refresh_analysis(
    store: ReportStore, report: SavedReport, request: ReportRequest, *, isolated: bool
) -> SavedReport:
    if request.dataset is None:
        raise AnalyticsError(
            "dataset_required", "Refreshing an analysis requires current history."
        )
    options = request.resolved_analysis or resolve_analysis(report.definition)
    assert options is not None
    if request.resolved_analysis is not None:
        store.check_revision(report, request.resolved_revision)
        expected = report.definition.analysis
        assert expected is not None
        # The host may bind rolling calendar dates once before reading history.
        candidate = options.model_copy(deep=True)
        if report.definition.period is not None:
            candidate.selection.start = expected.selection.start
            candidate.selection.end = expected.selection.end
        if candidate != expected:
            raise AnalyticsError(
                "report_conflict",
                "The resolved analysis differs from its saved definition.",
            )
    options.refuse_retired_topic_model()
    analysis_request = AnalysisRequest(
        operation="analysis",
        dataset=request.dataset,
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
        isinstance(action, GetReport) and refresh_on_open(report.definition)
    ):
        if report.definition.analysis is not None:
            return ReportResponse(
                reports=[refresh_analysis(store, report, request, isolated=isolated)]
            )
        report = refresh_query(store, report, request)
    return ReportResponse(reports=[report])


def refresh_query(
    store: ReportStore, report: SavedReport, request: ReportRequest
) -> SavedReport:
    query, result = request.resolved_query, request.query_result
    if query is None or result is None or request.resolved_revision is None:
        raise AnalyticsError(
            "query_required", "Refreshing a report requires its service query result."
        )
    store.check_revision(report, request.resolved_revision)
    definition = report.definition
    expected_parameters = dict(query.parameters)
    if definition.period is not None:
        for boundary in ("from", "to"):
            expected_parameters.pop(boundary, None)
    saved_parameters = dict(definition.parameters)
    if definition.period is not None:
        for boundary in ("from", "to"):
            saved_parameters.pop(boundary, None)
    if (
        query.sql != definition.sql
        or query.selection != definition.selection
        or query.nodes != definition.nodes
        or query.chart != definition.chart
        or expected_parameters != saved_parameters
    ):
        raise AnalyticsError(
            "report_conflict", "The resolved query differs from its saved definition."
        )
    provenance = result.provenance
    if (
        not isinstance(provenance, Provenance)
        or provenance.sql != query.sql
        or provenance.parameters != query.parameters
        or provenance.scope != query.selection
    ):
        raise AnalyticsError(
            "result_mismatch", "The service result does not match the resolved query."
        )
    rendered = result.model_copy(deep=True)
    if definition.chart is not None:
        validate_hint(rendered, definition.chart)
        rendered.visualization = definition.chart
    rendered.enforce_byte_limit(query.limits.max_bytes)
    return store.complete_refresh(report.id, report.revision, rendered)

"""Run saved reports through the same query engine as interactive analysis."""

from datetime import UTC, datetime, time, timedelta
from pathlib import Path
from zoneinfo import ZoneInfo

from ..chart import Chart
from ..models import Scalar
from ..sdk import Session, connect
from .models import (
    Definition,
    DeleteReport,
    DuplicateReport,
    FixedPeriod,
    GetReport,
    ListReports,
    RefreshReport,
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
    result = session.sql(report.definition.sql, bound_parameters(report.definition))
    if report.definition.chart is not None:
        Chart(result, report.definition.chart)
        result.visualization = report.definition.chart
    return store.complete_refresh(report.id, report.revision, result)


def execute(request: ReportRequest, directory: Path) -> ReportResponse:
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
    if isinstance(action, RefreshReport):
        store.check_revision(report, action.expected_revision)
    if isinstance(action, RefreshReport) or (
        isinstance(action, GetReport) and report.definition.refresh == "on_open"
    ):
        with connect(snapshot=request.snapshot) as session:
            report = refresh_report(store, report, session)
    return ReportResponse(reports=[report])

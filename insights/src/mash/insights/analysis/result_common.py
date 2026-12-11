"""Source-linked evidence pagination and shared analytical chart tables."""

import hashlib

from ..chart_validation import validate_hint
from ..errors import AnalyticsError
from ..models import ChartSpec, Column, Scalar
from ..result import QueryResult
from .controls import AnalysisPresentation
from .models import AnalysisProvenance, Member, MemberPage


def presentation_for(
    charts: dict[str, QueryResult], requested: AnalysisPresentation | None
) -> AnalysisPresentation:
    if requested is not None:
        return requested
    summary = charts.get("summary")
    if summary is not None and isinstance(summary.provenance, AnalysisProvenance):
        return summary.provenance.presentation
    return AnalysisPresentation()


def member_page(
    run_id: str, key: str, members: list[Member], limit: int, cursor: str | None
) -> MemberPage:
    if not 1 <= limit <= 1000:
        raise AnalyticsError(
            "invalid_page", "Member page limit must be 1 through 1000."
        )
    prefix = hashlib.sha256(f"{run_id}:{key}".encode()).hexdigest()[:16]
    offset = 0
    if cursor is not None:
        parts = cursor.split(":")
        if len(parts) != 2 or parts[0] != prefix or not parts[1].isdigit():
            raise AnalyticsError("invalid_cursor", "Cursor belongs to another result.")
        offset = int(parts[1])
        if offset > len(members):
            raise AnalyticsError("invalid_cursor", "Cursor is beyond the result.")
    end = offset + limit
    return MemberPage(
        run_id=run_id,
        members=members[offset:end],
        next_cursor=f"{prefix}:{end}" if end < len(members) else None,
    )


def chart_table(
    columns: list[tuple[str, str]],
    rows: list[list[Scalar]],
    provenance: AnalysisProvenance,
    chart: ChartSpec,
    presentation: AnalysisPresentation | None = None,
) -> QueryResult:
    result = QueryResult(
        columns=[Column(name=name, type=kind) for name, kind in columns],
        rows=rows,
        provenance=provenance.model_copy(
            update={"presentation": presentation or AnalysisPresentation()}, deep=True
        ),
        visualization=chart,
    )
    validate_hint(result, chart)
    return result

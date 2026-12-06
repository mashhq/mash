"""Immutable query composition compiled by the configured Mash service."""

from __future__ import annotations

import threading
from datetime import datetime
from typing import TYPE_CHECKING, Self

from pydantic import TypeAdapter

from . import source
from .analysis.models import AnalysisScope
from .analysis.scope import intersect
from .builder_expressions import (
    AliasExpression,
    Arithmetic,
    BinaryExpression,
    Dimension,
    DurationDimension,
    Filter,
    LiteralExpression,
    TimeBucket,
    TimeDimension,
    TotalExpression,
    all_of,
)
from .builder_models import (
    Aggregate,
    AggregateOp,
    BuilderSpec,
    Calculation,
    EvidenceOptions,
    Grain,
    Inspection,
    InspectRequest,
    Measure,
    Order,
    SessionOptions,
)
from .builder_result import BuilderQueryRequest, BuilderResponse, BuilderResult
from .models import ChartSpec, Limits
from .selection import canonical_scope

if TYPE_CHECKING:
    from .sdk import Session

INSPECTION_MAX_BYTES = 1024 * 1024


class QueryBuilder:
    """Compose a request without fetching history or compiling SQL locally.

    Every fluent method returns an independent builder. Field availability and
    compatible measure grains are validated against the service's catalogue.
    """

    def __init__(self, session: Session, *, grain: Grain | None = None):
        self._session = session
        self._spec = BuilderSpec(
            grain=grain, nodes=session._nodes, selection=session._scope
        ).model_copy(deep=True)

    @property
    def request(self) -> BuilderSpec:
        """Return an independent copy of the versioned service request."""
        return self._spec.model_copy(deep=True)

    def _replace(self, **changes: object) -> Self:
        updated = type(self)(self._session)
        updated._spec = BuilderSpec.model_validate(
            self._spec.model_dump() | changes
        ).model_copy(deep=True)
        return updated

    def measure(
        self, *names: str, alias: str | None = None, where: Filter | None = None
    ) -> Self:
        """Add named measures, optionally filtering each measure's population."""
        if not names or (alias is not None and len(names) != 1):
            raise ValueError("An alias requires exactly one measure.")
        additions = [Measure(name=name, alias=alias, filter=where) for name in names]
        return self._replace(measures=[*self._spec.measures, *additions])

    def aggregate(
        self,
        op: AggregateOp,
        field: str | None = None,
        *,
        alias: str,
        percentile: float | None = None,
        where: Filter | None = None,
    ) -> Self:
        aggregate = Aggregate(
            op=op, field=field, alias=alias, percentile=percentile, filter=where
        )
        return self._replace(aggregates=[*self._spec.aggregates, aggregate])

    def select(self, *fields: str) -> Self:
        """Choose row fields or the final column order of an aggregated result."""
        return self._replace(select=list(fields))

    def group_by(self, *dimensions: Dimension) -> Self:
        return self._replace(group_by=[*self._spec.group_by, *dimensions])

    def time_bucket(
        self,
        field: str,
        bucket: TimeBucket,
        *,
        alias: str,
        timezone: str = "UTC",
    ) -> Self:
        """Group instants using calendar boundaries in the named IANA time zone."""
        return self.group_by(
            TimeDimension(field=field, bucket=bucket, timezone=timezone, alias=alias)
        )

    def duration_bins(self, field: str, boundaries: list[int], *, alias: str) -> Self:
        return self.group_by(
            DurationDimension(field=field, boundaries=boundaries, alias=alias)
        )

    def where(self, predicate: Filter) -> Self:
        """Intersect a row predicate with the current global filter."""
        existing = self._spec.filter
        return self._replace(
            filter=predicate if existing is None else all_of(existing, predicate)
        )

    def having(self, predicate: Filter) -> Self:
        """Filter aggregate results using their aliases."""
        existing = self._spec.having
        return self._replace(
            having=predicate if existing is None else all_of(existing, predicate)
        )

    def calculate(self, alias: str, expression: Arithmetic) -> Self:
        calculation = Calculation(alias=alias, expression=expression)
        return self._replace(calculations=[*self._spec.calculations, calculation])

    def ratio(
        self, alias: str, numerator: str, denominator: str, *, scale: int | float = 1
    ) -> Self:
        """Divide aggregate aliases. A zero denominator produces a null value."""
        division = BinaryExpression(
            op="divide",
            left=AliasExpression(name=numerator),
            right=AliasExpression(name=denominator),
        )
        return self.calculate(
            alias,
            BinaryExpression(
                op="multiply", left=division, right=LiteralExpression(value=scale)
            ),
        )

    def order_by(self, *fields: str, descending: bool = False) -> Self:
        additions = [
            Order(field=field, direction="desc" if descending else "asc")
            for field in fields
        ]
        return self._replace(order_by=[*self._spec.order_by, *additions])

    def share(self, alias: str, field: str, *, scale: int | float = 1) -> Self:
        """Divide by the field's total after HAVING and before ordering or LIMIT."""
        return self.calculate(
            alias,
            BinaryExpression(
                op="multiply",
                left=BinaryExpression(
                    op="divide",
                    left=AliasExpression(name=field),
                    right=TotalExpression(name=field),
                ),
                right=LiteralExpression(value=scale),
            ),
        )

    def between(self, start: datetime | str, end: datetime | str) -> Self:
        """Intersect with inclusive start and exclusive end, both timezone-aware."""
        return self.scope(AnalysisScope.model_validate({"start": start, "end": end}))

    def scope(self, selection: AnalysisScope) -> Self:
        return self._replace(
            selection=canonical_scope(intersect(self._spec.selection, selection))
        )

    def session(self, *, idle_minutes: float = 30) -> Self:
        return self._replace(
            grain="sessions", session=SessionOptions(idle_minutes=idle_minutes)
        )

    def limit(self, rows: int) -> Self:
        """Limit result groups or detail rows before the response budget applies."""
        return self._replace(limit=rows)

    def with_limits(self, limits: Limits) -> Self:
        return self._replace(limits=limits)

    def evidence(self, *measures: str, limit: int = 100) -> Self:
        """Request contributing conversations for the selected measure aliases."""
        return self._replace(
            evidence=EvidenceOptions(limit=limit, measures=list(measures))
        )

    def inspect(self, *, cancel_event: threading.Event | None = None) -> Inspection:
        self._session._check_open()
        self._spec.validate_ready()
        return source.request(
            InspectRequest.model_validate(self._spec.model_dump()),
            TypeAdapter(Inspection),
            executable=self._session._executable,
            config=self._session._config,
            timeout_ms=self._spec.limits.timeout_ms,
            max_bytes=INSPECTION_MAX_BYTES,
            cancel_event=cancel_event,
        )

    def run(
        self,
        *,
        limits: Limits | None = None,
        chart: ChartSpec | None = None,
        cancel_event: threading.Event | None = None,
    ) -> BuilderResult:
        self._session._check_open()
        request = (
            self.with_limits(limits).request if limits is not None else self.request
        )
        request.validate_ready()
        response = source.request(
            BuilderQueryRequest(request=request, chart=chart),
            TypeAdapter(BuilderResponse),
            executable=self._session._executable,
            config=self._session._config,
            timeout_ms=request.limits.timeout_ms,
            max_bytes=request.limits.max_bytes,
            cancel_event=cancel_event,
        )
        return BuilderResult.from_response(response)

"""Dated project activity, recurring theme phases and their source evidence."""

from __future__ import annotations

from datetime import UTC, date, datetime, timedelta
from pathlib import Path
from typing import TYPE_CHECKING, Annotated, Literal

from pydantic import Field, model_validator

from ..errors import AnalyticsError
from ..models import ChartSpec, Record
from ..result import QueryResult
from .models import AnalysisCoverage, AnalysisProvenance, Member, MemberPage
from .result_common import chart_table, member_page

if TYPE_CHECKING:
    from ..chart import Chart

Interval = Literal["day", "week", "month"]
Count = Annotated[int, Field(ge=0, le=100_000)]
Indices = Annotated[list[Count], Field(max_length=100_000)]


class TimelineActivity(Record):
    period: str
    end: str
    unit_count: Count
    chat_count: Count


class PhaseActivity(Record):
    period: str
    end: str
    unit_count: Count
    support: Annotated[float, Field(ge=0, allow_inf_nan=False)]
    share: Annotated[float, Field(ge=0, le=1, allow_inf_nan=False)]


class ProjectPhase(Record):
    id: str
    topic_id: str
    topic_label: str
    signature: str
    label: str
    start: str
    end: str
    unit_indices: Indices
    activity: Annotated[list[PhaseActivity], Field(max_length=10_000)]


class FocusChange(Record):
    kind: Literal["focus_change"] = "focus_change"
    period: str
    from_topic_id: str
    to_topic_id: str
    unit_indices: Indices


class TimelineGap(Record):
    start: str
    end: str
    label: Literal["No analysed conversations"] = "No analysed conversations"


class TimelineCoverage(Record):
    analysed_units: Count
    dated_units: Count
    undated_units: Count
    unknown_time_messages: int
    start: str | None
    end: str | None
    sampled: bool


class TimelineData(Record):
    """Observed phase bands with exclusive end dates and original topic scores.

    Phase support is mixture weight or matching-unit count. A phase's evidence
    contains only units meeting that topic's qualification threshold. Activity
    dates describe selected dialogue and carry no project completion status.
    """

    kind: Literal["project_timeline"] = "project_timeline"
    format_version: Literal[1] = 1
    run_id: str
    interval: Interval
    min_share: Annotated[float, Field(ge=0, le=1, allow_inf_nan=False)]
    min_units: Annotated[int, Field(ge=1, le=100_000)]
    phases: Annotated[list[ProjectPhase], Field(max_length=10_000)]
    activity: Annotated[list[TimelineActivity], Field(max_length=10_000)]
    markers: Annotated[list[FocusChange], Field(max_length=10_000)]
    gaps: Annotated[list[TimelineGap], Field(max_length=10_000)]
    coverage: TimelineCoverage
    analysis_coverage: AnalysisCoverage
    warnings: list[str]
    provenance: AnalysisProvenance

    def table(self) -> QueryResult:
        """Return one row per recurring phase, preserving its source run."""
        result = chart_table(
            [
                ("phase_id", "VARCHAR"),
                ("topic_id", "VARCHAR"),
                ("topic_label", "VARCHAR"),
                ("label", "VARCHAR"),
                ("start", "DATE"),
                ("end", "DATE"),
                ("unit_count", "BIGINT"),
            ],
            [
                [
                    phase.id,
                    phase.topic_id,
                    phase.topic_label,
                    phase.label,
                    phase.start,
                    self.displayed_end(phase),
                    len(phase.unit_indices),
                ]
                for phase in self.phases
            ],
            self.provenance,
            ChartSpec(
                type="range_bar",
                x="start",
                x_end="end",
                y="topic_id",
                color="topic_id",
                title="Project phases",
                color_domain=list(dict.fromkeys(p.topic_id for p in self.phases)),
            ),
            self.provenance.presentation,
        )
        result.warnings.extend(self.warnings)
        return result

    def displayed_end(self, phase: ProjectPhase) -> str:
        """Return the exclusive end a chart draws; without units, the bin end."""
        return phase.end

    def chart(self) -> Chart:
        """Build a locally rendered chart with a calendar date axis."""
        from ..chart import Chart

        table = self.table()
        assert table.visualization is not None
        return Chart(table, table.visualization)

    def save(self, path: str | Path) -> None:
        """Export the phase chart as SVG, PNG or self-contained HTML."""
        self.chart().save(path)


class ProjectTimeline(TimelineData):
    """Standalone timeline retaining all source members across serialization."""

    units: Annotated[list[Member], Field(max_length=100_000)]

    @model_validator(mode="after")
    def evidence_indices(self) -> ProjectTimeline:
        if any(
            index >= len(self.units)
            for record in [*self.phases, *self.markers]
            for index in record.unit_indices
        ):
            raise ValueError("Timeline evidence indices exceed source units.")
        return self

    def displayed_end(self, phase: ProjectPhase) -> str:
        """Draw a band to the day after its last observed dialogue.

        Phase records keep whole calendar bins. Drawn to the end of its final
        week or month, a band would run past the last conversation and possibly
        past today.
        """
        end = date.fromisoformat(phase.end)
        limit_ms = datetime.combine(end, datetime.min.time(), UTC).timestamp() * 1000
        selected = self.provenance.request.selection.end
        if selected is not None:
            limit_ms = min(limit_ms, selected.timestamp() * 1000)
        latest = max(
            (
                timestamp
                for index in phase.unit_indices
                for timestamp in self.units[index].timestamps
                if timestamp < limit_ms
            ),
            default=None,
        )
        if latest is None:
            return phase.end
        try:
            last = datetime.fromtimestamp(latest / 1000, UTC).date()
        except (ValueError, OverflowError, OSError):
            return phase.end
        return min(phase.end, (last + timedelta(days=1)).isoformat())

    def members(
        self, phase_id: str, *, limit: int = 100, cursor: str | None = None
    ) -> MemberPage:
        """Page phase evidence with canonical chat, turn and message identities."""
        phase = next((phase for phase in self.phases if phase.id == phase_id), None)
        if phase is None:
            raise AnalyticsError("unknown_phase", "This phase is absent from the run.")
        return member_page(
            self.run_id,
            phase_id,
            [self.units[i] for i in phase.unit_indices],
            limit,
            cursor,
        )

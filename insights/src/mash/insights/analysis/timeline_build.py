"""Derive contiguous activity bands without interpolating missing observations."""

from __future__ import annotations

import hashlib
import math
from collections import defaultdict
from datetime import date, timedelta
from typing import TYPE_CHECKING

from ..errors import AnalyticsError
from .controls import AnalysisPresentation, TimelineOptions
from .days import local_day
from .project_timeline import (
    FocusChange,
    Interval,
    PhaseActivity,
    ProjectPhase,
    ProjectTimeline,
    TimelineActivity,
    TimelineCoverage,
    TimelineGap,
)
from .topic_merge import validate_weights

if TYPE_CHECKING:
    from .models import Member, Topic
    from .results import TopicResult

MAX_TIMELINE_ITEMS = 10_000


def period_bounds(day: date, interval: Interval) -> tuple[date, date]:
    if interval == "day":
        return day, day + timedelta(days=1)
    if interval == "week":
        start = day - timedelta(days=day.weekday())
        return start, start + timedelta(days=7)
    start = day.replace(day=1)
    end = (
        date(day.year + 1, 1, 1)
        if day.month == 12
        else date(day.year, day.month + 1, 1)
    )
    return start, end


def observed_periods(
    result: TopicResult, interval: Interval
) -> tuple[dict[date, set[int]], int]:
    periods: dict[date, set[int]] = defaultdict(set)
    request = result.provenance.request
    scope = request.selection
    earliest = scope.start.timestamp() * 1000 if scope.start else -math.inf
    latest = scope.end.timestamp() * 1000 if scope.end else math.inf
    discarded = 0
    for index, member in enumerate(result.units):
        for timestamp in set(member.timestamps):
            if not earliest <= timestamp < latest:
                continue
            try:
                start, _ = period_bounds(local_day(timestamp, request.zone), interval)
            except (ValueError, OverflowError, OSError):
                discarded += 1
                continue
            periods[start].add(index)
            bounded(len(periods))
    return dict(sorted(periods.items())), discarded


def zone_name(result: TopicResult) -> str:
    """How a warning names the zone its bins are in: "UTC" or "Europe/Berlin time"."""
    name = result.provenance.request.time_zone or "UTC"
    return "UTC" if name == "UTC" else f"{name} time"


def bounded(count: int) -> None:
    if count > MAX_TIMELINE_ITEMS:
        raise AnalyticsError(
            "timeline_too_large",
            "The timeline exceeds 10000 periods or phases. "
            "Choose a wider interval or a narrower date selection.",
        )


def topic_phases(
    result: TopicResult,
    topic: Topic,
    periods: dict[date, set[int]],
    options: TimelineOptions,
    presentation: AnalysisPresentation,
) -> list[ProjectPhase]:
    phases: list[ProjectPhase] = []
    weights = result.topic_weights[topic.id]
    threshold = (
        topic.qualification.threshold
        if topic.qualification
        else result.provenance.request.controls.category_threshold
        if result.score_kind == "cosine_similarity"
        else 0
    )
    signature = topic.signature or topic.id
    for period, indices in periods.items():
        matched = sorted(
            i for i in indices if weights[i] > 0 and weights[i] >= threshold
        )
        support = (
            math.fsum(weights[i] for i in indices)
            if result.score_kind == "mixture"
            else float(len(matched))
        )
        share = min(1.0, support / len(indices))
        if len(matched) < options.min_units or share < options.min_share:
            continue
        start, end = period_bounds(period, options.interval)
        activity = PhaseActivity(
            period=start.isoformat(),
            end=end.isoformat(),
            unit_count=len(matched),
            support=support,
            share=share,
        )
        if phases and phases[-1].end == activity.period:
            phase = phases[-1]
            phase.end = activity.end
            phase.activity.append(activity)
            phase.unit_indices.extend(matched)
            continue
        digest = hashlib.sha256(
            f"{signature}\0{topic.id}\0{activity.period}".encode()
        ).hexdigest()
        phase_id = f"phase-{digest[:24]}"
        phases.append(
            ProjectPhase(
                id=phase_id,
                topic_id=topic.id,
                topic_label=presentation.label(signature, topic.label),
                signature=signature,
                label=presentation.label(
                    phase_id, presentation.label(signature, topic.label)
                ),
                start=activity.period,
                end=activity.end,
                unit_indices=matched,
                activity=[activity],
            )
        )
        bounded(len(phases))
    for phase in phases:
        phase.unit_indices = sorted(set(phase.unit_indices))
    return phases


def focus_changes(
    phases: list[ProjectPhase], periods: dict[date, set[int]], interval: Interval
) -> list[FocusChange]:
    active: dict[str, list[tuple[float, ProjectPhase]]] = defaultdict(list)
    for phase in phases:
        for item in phase.activity:
            active[item.period].append((item.share, phase))
    markers: list[FocusChange] = []
    phase_evidence = {phase.id: set(phase.unit_indices) for phase in phases}
    previous: ProjectPhase | None = None
    previous_end: str | None = None
    previous_evidence: set[int] = set()
    for period, indices in periods.items():
        start, end = period_bounds(period, interval)
        ranked = sorted(active[start.isoformat()], key=lambda pair: -pair[0])
        # A tie does not identify a unique leading theme.
        current = ranked[0][1] if ranked else None
        if len(ranked) > 1 and math.isclose(ranked[0][0], ranked[1][0]):
            current = None
        evidence = (
            indices.intersection(phase_evidence[current.id]) if current else set()
        )
        if (
            current is not None
            and previous is not None
            and previous_end == start.isoformat()
            and previous.topic_id != current.topic_id
        ):
            markers.append(
                FocusChange(
                    period=start.isoformat(),
                    from_topic_id=previous.topic_id,
                    to_topic_id=current.topic_id,
                    unit_indices=sorted(previous_evidence.union(evidence)),
                )
            )
        previous, previous_end, previous_evidence = current, end.isoformat(), evidence
    return markers


def activity_bins(
    periods: dict[date, set[int]], units: list[Member], interval: Interval
) -> tuple[list[TimelineActivity], list[TimelineGap]]:
    activity: list[TimelineActivity] = []
    gaps: list[TimelineGap] = []
    for period, indices in periods.items():
        start, end = period_bounds(period, interval)
        if activity and activity[-1].end < start.isoformat():
            gaps.append(TimelineGap(start=activity[-1].end, end=start.isoformat()))
        chats = {(units[i].ref.source_id, units[i].ref.chat_id) for i in indices}
        activity.append(
            TimelineActivity(
                period=start.isoformat(),
                end=end.isoformat(),
                unit_count=len(indices),
                chat_count=len(chats),
            )
        )
    return activity, gaps


def build_timeline(
    result: TopicResult, options: TimelineOptions, presentation: AnalysisPresentation
) -> ProjectTimeline:
    validate_weights(result)
    periods, invalid_dates = observed_periods(result, options.interval)
    phases: list[ProjectPhase] = []
    for topic in result.visible_topics(presentation):
        phases.extend(topic_phases(result, topic, periods, options, presentation))
        bounded(len(phases))
    phases.sort(key=lambda phase: (phase.start, phase.topic_id))
    activity, gaps = activity_bins(periods, result.units, options.interval)
    dated = set().union(*periods.values()) if periods else set()
    coverage = TimelineCoverage(
        analysed_units=len(result.units),
        dated_units=len(dated),
        undated_units=len(result.units) - len(dated),
        unknown_time_messages=result.coverage.unknown_time_messages,
        start=activity[0].period if activity else None,
        end=activity[-1].end if activity else None,
        sampled=result.coverage.sampled,
    )
    warnings = list(result.warnings)
    warnings.append(
        "Phases describe dated dialogue meeting the selected support thresholds. "
        f"Boundaries use calendar bins in {zone_name(result)}. Changes mark a "
        "different leading theme in adjacent observed bins."
    )
    warnings.append(
        "Each unit contributes in every period containing selected dialogue. "
        "Periods and overlapping themes can count the same unit more than once."
    )
    if coverage.undated_units or coverage.unknown_time_messages or invalid_dates:
        warnings.append(
            "Some dialogue has unknown or unusable dates. Undated units remain "
            "in the source evidence and cannot be placed on the timeline."
        )
    if result.coverage.sampled:
        warnings.append("This timeline describes the analysed sample.")
    return ProjectTimeline(
        run_id=result.run_id,
        interval=options.interval,
        min_share=options.min_share,
        min_units=options.min_units,
        phases=phases,
        activity=activity,
        markers=focus_changes(phases, periods, options.interval),
        gaps=gaps,
        coverage=coverage,
        analysis_coverage=result.coverage.model_copy(deep=True),
        warnings=warnings,
        provenance=result.provenance.model_copy(
            update={"presentation": presentation.model_copy(deep=True)}, deep=True
        ),
        units=[member.model_copy(deep=True) for member in result.units],
    )

"""Disjoint topic coverage and paginated evidence for material outside themes."""

from __future__ import annotations

from typing import TYPE_CHECKING, Literal

from pydantic import Field

from ..errors import AnalyticsError
from ..models import Record
from .models import Member, MemberPage
from .result_common import member_page

if TYPE_CHECKING:
    from .results import TopicResult

OtherReason = Literal[
    "all", "below_support", "unassigned", "focus_excluded", "acknowledgement_excluded"
]


class TopicFiltering(Record):
    """Disjoint upstream exclusions, separate from modelled Other units."""

    empty_units: int
    subagent_excluded_units: int
    acknowledgement_excluded_units: int
    cleaned_empty_units: int
    sampled_out_units: int
    unusable_units: int


class TopicOtherSummary(Record):
    """Modelled units partition into qualified, below-support, and unassigned.

    Below-support units meet a topic's weight threshold but only in topics that
    failed support requirements. Unassigned units meet no topic's threshold.
    Focus exclusions and upstream filtering are separate from that partition.
    Counts always describe units, including turns when analysing a single chat.
    """

    selected_units: int
    modelled_units: int
    qualified_units: int
    other_units: int
    below_support_units: int
    unassigned_units: int
    focus_excluded_units: int
    filtering: TopicFiltering
    unaccounted_units: int
    warnings: list[str] = Field(default_factory=list)


def topic_memberships(result: TopicResult) -> tuple[list[Member], list[Member]]:
    """Return disjoint below-support and unassigned lists in source order."""
    qualified = [False] * len(result.units)
    supported = [False] * len(result.units)
    for topic in result.topics:
        support = topic.qualification
        threshold = support.threshold if support else 0
        visible = support is None or support.status == "qualified"
        weights = result.topic_weights[topic.id]
        if len(weights) != len(result.units):
            raise AnalyticsError("invalid_topics", "Topic weights differ from units.")
        for index, weight in enumerate(weights):
            if weight > 0 and weight >= threshold:
                supported[index] = True
                qualified[index] |= visible
    below_support, unassigned = [], []
    for index, unit in enumerate(result.units):
        if qualified[index]:
            continue
        if supported[index]:
            below_support.append(unit)
        else:
            unassigned.append(unit)
    return below_support, unassigned


def other_summary(result: TopicResult) -> TopicOtherSummary:
    below_support, unassigned = topic_memberships(result)
    coverage = result.coverage
    filtering = TopicFiltering(
        empty_units=coverage.empty_units,
        subagent_excluded_units=coverage.subagent_excluded_units,
        acknowledgement_excluded_units=coverage.acknowledgement_excluded_units,
        cleaned_empty_units=coverage.cleaned_empty_units,
        sampled_out_units=coverage.sampled_out_units,
        unusable_units=coverage.unusable_units,
    )
    accounted = (
        len(result.units)
        + coverage.focus_excluded_units
        + filtering.empty_units
        + filtering.subagent_excluded_units
        + filtering.acknowledgement_excluded_units
        + filtering.cleaned_empty_units
        + filtering.sampled_out_units
        + filtering.unusable_units
    )
    if accounted > coverage.selected_units:
        raise AnalyticsError(
            "invalid_coverage", "Topic coverage exceeds the selected unit count."
        )
    warnings = []
    if accounted < coverage.selected_units:
        warnings.append("Stored coverage leaves some selected units unaccounted for.")
    if len(result.focus_excluded) < coverage.focus_excluded_units:
        warnings.append("Some focus exclusions have no stored member references.")
    if len(result.acknowledgement_excluded) < filtering.acknowledgement_excluded_units:
        warnings.append(
            "Some acknowledgement exclusions have no stored member references."
        )
    other_count = len(below_support) + len(unassigned)
    return TopicOtherSummary(
        selected_units=coverage.selected_units,
        modelled_units=len(result.units),
        qualified_units=len(result.units) - other_count,
        other_units=other_count,
        below_support_units=len(below_support),
        unassigned_units=len(unassigned),
        focus_excluded_units=coverage.focus_excluded_units,
        filtering=filtering,
        unaccounted_units=coverage.selected_units - accounted,
        warnings=warnings,
    )


def other_members(
    result: TopicResult, reason: OtherReason, limit: int, cursor: str | None
) -> MemberPage:
    """Page modelled Other units, or explicitly selected exclusion evidence."""
    if reason in {"all", "below_support", "unassigned"}:
        below_support, unassigned = topic_memberships(result)
        members = {
            "all": [*below_support, *unassigned],
            "below_support": below_support,
            "unassigned": unassigned,
        }[reason]
    elif reason == "focus_excluded":
        members = [entry.member for entry in result.focus_excluded]
    elif reason == "acknowledgement_excluded":
        members = result.acknowledgement_excluded
    else:
        raise AnalyticsError("invalid_reason", "Choose a supported Other reason.")
    return member_page(result.run_id, f"other:{reason}", members, limit, cursor)

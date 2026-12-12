"""Materialized analysis results and source-linked evidence pages."""

from __future__ import annotations

from collections import defaultdict
from collections.abc import Sequence
from datetime import timedelta
from typing import Annotated, Literal

from pydantic import Field, TypeAdapter

from ..errors import AnalyticsError
from ..models import ChartSpec, Record
from ..result import QueryResult
from .cluster_result import ClusterResult as ClusterResult
from .controls import AnalysisPresentation, TimelineOptions
from .days import local_day
from .models import (
    AnalysisCoverage,
    AnalysisPreview,
    AnalysisProvenance,
    Member,
    MemberPage,
    PreparationChanges,
    PreparedAnalysis,
    ScoredMember,
    Topic,
)
from .project_timeline import Interval, ProjectTimeline, TimelineData
from .result_common import chart_table, member_page, presentation_for
from .topic_other import OtherReason, TopicOtherSummary


class TopicResult(Record):
    kind: Literal["topics"] = "topics"
    format_version: Literal[1] = 1
    run_id: str
    unit: Literal["chat", "turn"]
    text: Literal["user", "dialogue"]
    topics: list[Topic]
    units: list[Member]
    topic_weights: dict[str, list[float]]
    coverage: AnalysisCoverage
    provenance: AnalysisProvenance
    warnings: list[str] = Field(default_factory=list)
    charts: dict[str, QueryResult] = Field(default_factory=dict)
    phases: TimelineData | None = None
    score_kind: Literal["mixture", "cosine_similarity", "assignment"] = "mixture"
    unclassified: list[Member] = Field(default_factory=list)
    focus_excluded: list[ScoredMember] = Field(default_factory=list)
    acknowledgement_excluded: list[Member] = Field(default_factory=list)
    preparation_changes: PreparationChanges = Field(default_factory=PreparationChanges)

    def merge(self, topic_ids: Sequence[str], *, label: str) -> TopicResult:
        """Return a derived result with selected topics aggregated under a label.

        Mixtures sum weights, assignments unite membership, and category matches
        take the maximum cosine score. Support, examples, charts and Other counts
        are recomputed. The returned provenance records the parent and operation.
        Terms aggregate the retained terms, whose full vocabulary is unavailable.
        """
        from .topic_merge import merge_topics

        return merge_topics(self, topic_ids, label=label)

    def other_summary(self) -> TopicOtherSummary:
        """Count modelled Other units separately from focus and upstream exclusions."""
        from .topic_other import other_summary

        return other_summary(self)

    def other_members(
        self,
        *,
        reason: OtherReason = "all",
        limit: int = 100,
        cursor: str | None = None,
    ) -> MemberPage:
        """Page Other evidence. The default includes modelled Other units only.

        Select focus_excluded or acknowledgement_excluded to inspect those
        upstream exclusions separately. The summary reports counts for filtering
        stages whose individual references are unavailable in stored results.
        """
        from .topic_other import other_members

        return other_members(self, reason, limit, cursor)

    def wordcloud(
        self, topic_id: str, *, presentation: AnalysisPresentation | None = None
    ) -> QueryResult:
        """Return one theme's measured term weights with a word-cloud hint."""
        presentation = presentation_for(self.charts, presentation)
        topic = next((topic for topic in self.topics if topic.id == topic_id), None)
        if topic is None:
            raise AnalyticsError(
                "unknown_topic", "This topic does not exist in this run."
            )
        if not topic.terms:
            filtered = (
                self.score_kind != "mixture"
                or self.provenance.request.controls.label_exclude_terms
                or self.provenance.request.controls.label_exclude_paths
            )
            raise AnalyticsError(
                "topic_terms_unavailable",
                "This theme has no display terms. Review its matching chats "
                "or label exclusions."
                if filtered
                else "Rerun this analysis to obtain measured term weights "
                "for its word cloud.",
            )
        specification = ChartSpec(
            type="wordcloud",
            x="term",
            y="weight",
            color="topic_id",
            color_domain=[topic.id for topic in self.topics],
            title=presentation.label(topic.signature, topic.label),
        )
        result = chart_table(
            [("term", "VARCHAR"), ("weight", "DOUBLE"), ("topic_id", "VARCHAR")],
            [[term.term, term.weight, topic.id] for term in topic.terms],
            self.provenance,
            specification,
            presentation,
        )
        result.warnings.append(
            "Word placement can vary with the renderer and fonts. Terms that do not "
            "fit remain available in the table."
        )
        if topic.term_basis == "merged_stored_terms":
            result.warnings.append(
                "These terms aggregate the stored terms of merged topics, weighted "
                "by their support. Full original vocabularies are unavailable."
            )
        return result

    def members(
        self,
        topic_id: str,
        *,
        limit: int = 100,
        cursor: str | None = None,
        qualifying_only: bool = True,
    ) -> MemberPage:
        if topic_id not in self.topic_weights:
            raise AnalyticsError(
                "unknown_topic", "This topic does not exist in this run."
            )
        topic = next(topic for topic in self.topics if topic.id == topic_id)
        threshold = (
            topic.qualification.threshold if topic.qualification is not None else 0
        )
        members = [
            member.model_copy(update={"weight": weight})
            for member, weight in zip(
                self.units, self.topic_weights[topic_id], strict=True
            )
            if not qualifying_only or (weight > 0 and weight >= threshold)
        ]
        members.sort(key=lambda member: -(member.weight or 0))
        return member_page(
            self.run_id, f"{topic_id}:{qualifying_only}", members, limit, cursor
        )

    def visible_topics(self, presentation: AnalysisPresentation) -> list[Topic]:
        return [
            topic.model_copy(
                update={"label": presentation.label(topic.signature, topic.label)}
            )
            for topic in self.topics
            if presentation.show_excluded
            or topic.qualification is None
            or topic.qualification.status == "qualified"
        ]

    def with_presentation(
        self, presentation: AnalysisPresentation | None = None
    ) -> TopicResult:
        presentation = presentation_for(self.charts, presentation)
        result = self.model_copy(deep=True)
        result.charts = {
            "summary": self.table(presentation=presentation),
            "timeline": self.timeline(presentation=presentation),
        }
        result.charts.update(
            {
                f"wordcloud:{topic.id}": self.wordcloud(
                    topic.id, presentation=presentation
                )
                for topic in self.topics
                if topic.terms
            }
        )
        options = self.provenance.request.timeline
        result.phases = None
        if options is not None:
            timeline = self.project_timeline(
                interval=options.interval,
                min_share=options.min_share,
                min_units=options.min_units,
                presentation=presentation,
            )
            result.phases = TimelineData.model_validate(
                timeline.model_dump(exclude={"units"})
            )
            result.charts["phases"] = timeline.table()
        return result

    def project_timeline(
        self,
        *,
        interval: Interval | None = None,
        min_share: float | None = None,
        min_units: int | None = None,
        presentation: AnalysisPresentation | None = None,
    ) -> ProjectTimeline:
        """Derive recurring project phases from this run's measured topic scores.

        Phases join adjacent calendar bins, in the request's time zone, meeting
        min_share and min_units. Evidence retains original source identities and
        timestamps, including undated units.
        """
        from .timeline_build import build_timeline

        stored = self.provenance.request.timeline or TimelineOptions()
        return build_timeline(
            self,
            TimelineOptions(
                interval=interval if interval is not None else stored.interval,
                min_share=min_share if min_share is not None else stored.min_share,
                min_units=min_units if min_units is not None else stored.min_units,
            ),
            presentation_for(self.charts, presentation),
        )

    def table(self, *, presentation: AnalysisPresentation | None = None) -> QueryResult:
        presentation = presentation_for(self.charts, presentation)
        topics = self.visible_topics(presentation)
        value = "matched_units" if self.score_kind != "mixture" else "weighted_units"
        return chart_table(
            [
                ("topic_id", "VARCHAR"),
                ("label", "VARCHAR"),
                (
                    value,
                    "BIGINT" if self.score_kind != "mixture" else "DOUBLE",
                ),
            ],
            [
                [
                    topic.id,
                    topic.label,
                    topic.matched_units
                    if self.score_kind != "mixture"
                    else topic.weighted_units,
                ]
                for topic in topics
            ],
            self.provenance,
            ChartSpec(
                type="bar",
                x="label",
                y=value,
                color="label",
                title="Themes",
                color_domain=[topic.label for topic in topics],
                y_title=(
                    f"{self.unit}s"
                    if self.score_kind != "mixture"
                    else f"{self.unit} contribution"
                ).capitalize(),
            ),
            presentation,
        )

    def timeline(
        self,
        *,
        interval: Literal["day", "week", "month"] = "week",
        presentation: AnalysisPresentation | None = None,
    ) -> QueryResult:
        if interval not in {"day", "week", "month"}:
            raise AnalyticsError("invalid_interval", "Choose day, week, or month.")
        totals: dict[tuple[str, str], float] = defaultdict(float)
        presentation = presentation_for(self.charts, presentation)
        topics = self.visible_topics(presentation)
        categories = self.score_kind == "cosine_similarity"
        counts = self.score_kind != "mixture"
        value = "matched_units" if counts else "weighted_units"
        for topic in topics:
            for member, weight in zip(
                self.units, self.topic_weights[topic.id], strict=True
            ):
                if counts:
                    threshold = (
                        topic.qualification.threshold
                        if topic.qualification
                        else self.provenance.request.controls.category_threshold
                    )
                    weight = float(weight > 0 and weight >= threshold)
                periods = set()
                for timestamp in member.timestamps:
                    day = local_day(timestamp, self.provenance.request.zone)
                    if interval == "week":
                        day -= timedelta(days=day.weekday())
                    elif interval == "month":
                        day = day.replace(day=1)
                    periods.add(day.isoformat())
                for period in periods:
                    totals[(period, topic.id)] += weight
        labels = {topic.id: topic.label for topic in topics}
        result = chart_table(
            [
                ("period", "DATE"),
                ("topic_id", "VARCHAR"),
                ("label", "VARCHAR"),
                (value, "BIGINT" if counts else "DOUBLE"),
            ],
            [
                [period, topic, labels[topic], int(total) if counts else total]
                for (period, topic), total in sorted(totals.items())
            ],
            self.provenance,
            ChartSpec(
                type="line" if categories else "stacked_area",
                x="period",
                y=value,
                color="label",
                color_domain=[topic.label for topic in topics],
                title="Themes over time",
                # A unit counts once in every period it touched, so the axis
                # counts unit-periods, not units.
                y_title=(
                    f"{self.unit}-{interval}s"
                    if counts
                    else f"weighted {self.unit}-{interval}s"
                ).capitalize(),
            ),
            presentation,
        )
        if self.score_kind == "assignment":
            result.warnings.append(
                "Assigned units are counted in every period containing selected "
                "dialogue; totals across periods may exceed the summary."
            )
        elif categories:
            result.warnings.append(
                "Matching units are counted in every period containing selected "
                "dialogue; categories can overlap."
            )
        else:
            result.warnings.append(
                "Each unit contributes its topic weight in every period "
                "containing selected dialogue; totals may exceed the summary."
            )
        return result


AnalysisResult = Annotated[
    AnalysisPreview | PreparedAnalysis | TopicResult | ClusterResult,
    Field(discriminator="kind"),
]
RESULT = TypeAdapter(AnalysisResult)

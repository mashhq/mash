"""Materialized analysis results and source-linked evidence pages."""

from __future__ import annotations

import hashlib
from collections import defaultdict
from datetime import UTC, datetime, timedelta
from typing import TYPE_CHECKING, Annotated, Literal

from pydantic import Field, TypeAdapter

from ..errors import AnalyticsError
from ..models import ChartSpec, Column, Record, Scalar
from ..result import QueryResult
from .models import (
    AnalysisCoverage,
    AnalysisPreview,
    AnalysisProvenance,
    Cluster,
    Member,
    MemberPage,
    PreparedAnalysis,
    Topic,
)

if TYPE_CHECKING:
    from ..chart import Chart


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
) -> QueryResult:
    result = QueryResult(
        columns=[Column(name=name, type=kind) for name, kind in columns],
        rows=rows,
        provenance=provenance,
        visualization=chart,
    )
    result.attach_chart()
    return result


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

    def wordcloud(self, topic_id: str) -> Chart:
        """Render measured term associations for one theme with native Vega."""
        from ..chart import Chart

        topic = next((topic for topic in self.topics if topic.id == topic_id), None)
        if topic is None:
            raise AnalyticsError(
                "unknown_topic", "This topic does not exist in this run."
            )
        if not topic.terms:
            raise AnalyticsError(
                "topic_terms_unavailable",
                "Rerun this analysis to obtain measured term weights "
                "for its word cloud.",
            )
        specification = ChartSpec(
            type="wordcloud",
            x="term",
            y="weight",
            color="topic_id",
            color_domain=[topic.id for topic in self.topics],
            title=topic.label,
        )
        result = chart_table(
            [("term", "VARCHAR"), ("weight", "DOUBLE"), ("topic_id", "VARCHAR")],
            [[term.term, term.weight, topic.id] for term in topic.terms],
            self.provenance,
            specification,
        )
        result.warnings.append(
            "Word placement can vary with the renderer and fonts. Terms that do not "
            "fit remain available in the table."
        )
        return Chart(result, specification)

    def members(
        self, topic_id: str, *, limit: int = 100, cursor: str | None = None
    ) -> MemberPage:
        if topic_id not in self.topic_weights:
            raise AnalyticsError(
                "unknown_topic", "This topic does not exist in this run."
            )
        members = [
            member.model_copy(update={"weight": weight})
            for member, weight in zip(
                self.units, self.topic_weights[topic_id], strict=True
            )
            if weight > 0
        ]
        members.sort(key=lambda member: -(member.weight or 0))
        return member_page(self.run_id, topic_id, members, limit, cursor)

    def table(self) -> QueryResult:
        return chart_table(
            [
                ("topic_id", "VARCHAR"),
                ("label", "VARCHAR"),
                ("weighted_units", "DOUBLE"),
            ],
            [[topic.id, topic.label, topic.weighted_units] for topic in self.topics],
            self.provenance,
            ChartSpec(
                type="bar",
                x="label",
                y="weighted_units",
                color="label",
                title="Themes",
                color_domain=[topic.label for topic in self.topics],
            ),
        )

    def timeline(
        self, *, interval: Literal["day", "week", "month"] = "week"
    ) -> QueryResult:
        if interval not in {"day", "week", "month"}:
            raise AnalyticsError("invalid_interval", "Choose day, week, or month.")
        totals: dict[tuple[str, str], float] = defaultdict(float)
        for topic in self.topics:
            for member, weight in zip(
                self.units, self.topic_weights[topic.id], strict=True
            ):
                periods = set()
                for timestamp in member.timestamps:
                    day = datetime.fromtimestamp(timestamp / 1000, UTC).date()
                    if interval == "week":
                        day -= timedelta(days=day.weekday())
                    elif interval == "month":
                        day = day.replace(day=1)
                    periods.add(day.isoformat())
                for period in periods:
                    totals[(period, topic.id)] += weight
        labels = {topic.id: topic.label for topic in self.topics}
        result = chart_table(
            [
                ("period", "DATE"),
                ("topic_id", "VARCHAR"),
                ("label", "VARCHAR"),
                ("weighted_units", "DOUBLE"),
            ],
            [
                [period, topic, labels[topic], value]
                for (period, topic), value in sorted(totals.items())
            ],
            self.provenance,
            ChartSpec(
                type="stacked_area",
                x="period",
                y="weighted_units",
                color="label",
                color_domain=[topic.label for topic in self.topics],
                title="Themes over time",
            ),
        )
        result.warnings.append(
            "Each unit contributes its topic weight in every period "
            "containing selected dialogue; totals may exceed the summary."
        )
        return result


class ClusterResult(Record):
    kind: Literal["clusters"] = "clusters"
    format_version: Literal[1] = 1
    run_id: str
    unit: Literal["chat", "turn"]
    text: Literal["user", "dialogue"]
    clusters: list[Cluster]
    ungrouped_count: int
    membership: list[Member]
    coverage: AnalysisCoverage
    provenance: AnalysisProvenance
    warnings: list[str] = Field(default_factory=list)
    charts: dict[str, QueryResult] = Field(default_factory=dict)

    def members(
        self, cluster_id: str | None, *, limit: int = 100, cursor: str | None = None
    ) -> MemberPage:
        if cluster_id is not None and cluster_id not in {
            group.id for group in self.clusters
        }:
            raise AnalyticsError(
                "unknown_cluster", "This group does not exist in this run."
            )
        selected = [
            member for member in self.membership if member.cluster_id == cluster_id
        ]
        return member_page(self.run_id, str(cluster_id), selected, limit, cursor)

    def table(self) -> QueryResult:
        rows: list[list[Scalar]] = [
            [group.id, group.label, group.unit_count] for group in self.clusters
        ]
        if self.ungrouped_count:
            rows.append([None, "Ungrouped", self.ungrouped_count])
        return chart_table(
            [("cluster_id", "VARCHAR"), ("label", "VARCHAR"), ("unit_count", "BIGINT")],
            rows,
            self.provenance,
            ChartSpec(
                type="bar",
                x="label",
                y="unit_count",
                color="label",
                title="Related chats",
                color_domain=[str(row[1]) for row in rows],
            ),
        )

    def map(self, *, max_points: int = 2000, seed: int = 0) -> QueryResult:
        if not 1 <= max_points <= 10000:
            raise AnalyticsError("invalid_map", "Map limit must be 1 through 10000.")
        selected = sorted(
            self.membership,
            key=lambda member: hashlib.sha256(
                f"{seed}:{member.ref.model_dump_json()}".encode()
            ).digest(),
        )[:max_points]
        labels = {group.id: group.label for group in self.clusters}
        result = chart_table(
            [
                ("x", "DOUBLE"),
                ("y", "DOUBLE"),
                ("cluster_id", "VARCHAR"),
                ("label", "VARCHAR"),
                ("source_id", "VARCHAR"),
                ("chat_id", "VARCHAR"),
                ("turn_id", "VARCHAR"),
                ("title", "VARCHAR"),
            ],
            [
                [
                    member.x,
                    member.y,
                    member.cluster_id,
                    labels.get(member.cluster_id, "Ungrouped"),
                    member.ref.source_id,
                    member.ref.chat_id,
                    member.ref.turn_id,
                    member.title,
                ]
                for member in selected
            ],
            self.provenance,
            ChartSpec(
                type="scatter",
                x="x",
                y="y",
                color="label",
                title="Related chats",
                color_domain=[group.label for group in self.clusters]
                + (["Ungrouped"] if self.ungrouped_count else []),
            ),
        )
        result.truncated = len(selected) < len(self.membership)
        result.warnings.append(
            "PCA projection is a two-dimensional view of groups fitted "
            "in the original embedding space."
        )
        return result


AnalysisResult = Annotated[
    AnalysisPreview | PreparedAnalysis | TopicResult | ClusterResult,
    Field(discriminator="kind"),
]
RESULT = TypeAdapter(AnalysisResult)

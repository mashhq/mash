"""Materialized cluster results and presentation-only map settings."""

from __future__ import annotations

import hashlib
from typing import Literal

from pydantic import Field

from ..errors import AnalyticsError
from ..models import ChartSpec, Record, Scalar
from ..result import QueryResult
from .controls import AnalysisPresentation
from .models import (
    AnalysisCoverage,
    AnalysisProvenance,
    Cluster,
    Member,
    MemberPage,
    PreparationChanges,
    Projection,
    ScoredMember,
)
from .result_common import chart_table, member_page, presentation_for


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
    focus_excluded: list[ScoredMember] = Field(default_factory=list)
    preparation_changes: PreparationChanges = Field(default_factory=PreparationChanges)
    projection: Projection = Field(default_factory=Projection)
    acknowledgement_excluded: list[Member] = Field(default_factory=list)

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

    def with_presentation(
        self, presentation: AnalysisPresentation | None = None
    ) -> ClusterResult:
        presentation = presentation_for(self.charts, presentation)
        result = self.model_copy(deep=True)
        result.charts = {
            "summary": self.table(presentation=presentation),
            "groups": self.map(
                seed=self.provenance.request.seed,
                presentation=presentation,
                layout="groups",
            ),
            "map": self.map(
                seed=self.provenance.request.seed, presentation=presentation
            ),
        }
        return result

    def table(self, *, presentation: AnalysisPresentation | None = None) -> QueryResult:
        presentation = presentation_for(self.charts, presentation)
        rows: list[list[Scalar]] = [
            [
                group.id,
                presentation.label(group.signature, group.label),
                group.unit_count,
            ]
            for group in self.clusters
        ]
        if self.ungrouped_count and presentation.show_ungrouped:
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
                y_title=f"{self.unit}s".capitalize(),
            ),
            presentation,
        )

    def map(
        self,
        *,
        max_points: int = 2000,
        seed: int = 0,
        presentation: AnalysisPresentation | None = None,
        layout: Literal["map", "groups"] = "map",
    ) -> QueryResult:
        """Show the semantic map or compact membership regions on one canvas.

        Both tables retain original coordinates and source identity. Regions pack
        group centers and scale each group's projected shape into its own area.
        Display position expresses membership.
        """
        if layout not in {"map", "groups"}:
            raise AnalyticsError("invalid_map", "Choose map or groups layout.")
        if not 1 <= max_points <= 10000:
            raise AnalyticsError("invalid_map", "Map limit must be 1 through 10000.")
        presentation = presentation_for(self.charts, presentation)
        eligible = [
            member
            for member in self.membership
            if layout == "groups"
            or presentation.show_ungrouped
            or member.cluster_id is not None
        ]
        selected = sorted(
            eligible,
            key=lambda member: hashlib.sha256(
                f"{seed}:{member.ref.model_dump_json()}".encode()
            ).digest(),
        )[:max_points]
        truncated = len(selected) < len(eligible)
        if layout == "groups" and not presentation.show_ungrouped:
            selected = [member for member in selected if member.cluster_id is not None]
        labels = {
            group.id: presentation.label(group.signature, group.label)
            for group in self.clusters
        }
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
                color="cluster_id",
                title="Related chats",
                layout="regions" if layout == "groups" else None,
                color_domain=list(labels),
            ),
            presentation,
        )
        result.truncated = truncated
        if layout == "map" and not self.projection.fitted:
            result.warnings.append(
                "This selection has too few distinct points for the chosen map. "
                "Point positions carry no similarity meaning."
            )
        return result

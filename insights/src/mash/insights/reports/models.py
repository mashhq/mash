"""Saved report definitions are separate from their source-bound results."""

from __future__ import annotations

from datetime import date
from typing import Annotated, Literal
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError

from pydantic import Field, field_validator, model_validator

from ..analysis.controls import AnalysisPresentation
from ..analysis.models import AnalysisOptions, EmbeddingBatch
from ..analysis.results import ClusterResult, TopicResult
from ..models import ChartSpec, Dataset, QueryRequest, QueryScope, Record, Scalar
from ..result import QueryResult

ReportId = Annotated[str, Field(pattern=r"^[0-9a-f]{32}$")]


class FixedPeriod(Record):
    mode: Literal["fixed"] = "fixed"
    start: date
    end: date

    @model_validator(mode="after")
    def ordered(self) -> FixedPeriod:
        if self.end <= self.start:
            raise ValueError("The end date must follow the start date.")
        return self


class RollingPeriod(Record):
    mode: Literal["rolling"] = "rolling"
    days: Annotated[int, Field(ge=1, le=36500)] = 30


Period = Annotated[FixedPeriod | RollingPeriod, Field(discriminator="mode")]


class Definition(Record):
    name: Annotated[str, Field(min_length=1, max_length=160)]
    collection: Annotated[str, Field(min_length=1, max_length=160)] = "My reports"
    sql: Annotated[str, Field(min_length=1, max_length=100_000)] | None = None
    analysis: AnalysisOptions | None = None
    parameters: dict[str, Scalar] = Field(default_factory=dict)
    period: Period | None = None
    time_zone: str = "UTC"
    chart: ChartSpec | None = None
    show_legend: bool = True
    refresh: Literal["manual", "on_open"] = "manual"
    nodes: list[str] | None = None
    selection: QueryScope | None = None
    analysis_presentation: AnalysisPresentation = Field(
        default_factory=AnalysisPresentation
    )

    @field_validator("name", "collection", "sql")
    @classmethod
    def not_blank(cls, value: str | None) -> str | None:
        if value is not None and not value.strip():
            raise ValueError("This value cannot be blank.")
        return value

    @model_validator(mode="after")
    def one_operation(self) -> Definition:
        if self.selection is not None and self.analysis is not None:
            raise ValueError("Set analysis selection within the analysis options.")
        if (self.sql is None) == (self.analysis is None):
            raise ValueError("A saved view requires exactly one query or analysis.")
        if self.analysis is not None and self.analysis.action not in {
            "topics",
            "clusters",
        }:
            raise ValueError("Save a topics or clusters analysis.")
        return self

    @field_validator("time_zone")
    @classmethod
    def known_time_zone(cls, value: str) -> str:
        try:
            ZoneInfo(value)
        except (ValueError, ZoneInfoNotFoundError) as error:
            raise ValueError("Choose a known IANA time zone.") from error
        return value


class SavedReport(Record):
    format_version: Literal[1] = 1
    id: ReportId
    revision: Annotated[int, Field(ge=1)]
    created_at: str
    updated_at: str
    definition: Definition
    result: QueryResult | TopicResult | ClusterResult | None = None
    needs_refresh: bool = True


class ListReports(Record):
    action: Literal["list"]


class GetReport(Record):
    action: Literal["get"]
    id: ReportId


class SaveReport(Record):
    action: Literal["save"]
    definition: Definition
    id: ReportId | None = None
    expected_revision: Annotated[int, Field(ge=1)] | None = None

    @model_validator(mode="after")
    def existing_revision(self) -> SaveReport:
        if (self.id is None) != (self.expected_revision is None):
            raise ValueError("Updating a report requires its id and revision.")
        return self


class DeleteReport(Record):
    action: Literal["delete"]
    id: ReportId
    expected_revision: Annotated[int, Field(ge=1)]


class DuplicateReport(Record):
    action: Literal["duplicate"]
    id: ReportId
    expected_revision: Annotated[int, Field(ge=1)]
    name: Annotated[str, Field(min_length=1, max_length=160)]


class RefreshReport(Record):
    action: Literal["refresh"]
    id: ReportId
    expected_revision: Annotated[int, Field(ge=1)]


Action = Annotated[
    ListReports
    | GetReport
    | SaveReport
    | DeleteReport
    | DuplicateReport
    | RefreshReport,
    Field(discriminator="action"),
]


class ReportRequest(Record):
    operation: Literal["report"]
    dataset: Dataset | None = None
    query_result: QueryResult | None = None
    request: Action
    embedding_batch: EmbeddingBatch | None = None
    resolved_analysis: AnalysisOptions | None = None
    resolved_revision: int | None = None
    resolved_query: QueryRequest | None = None


class ReportInspectRequest(Record):
    operation: Literal["report_inspect"]
    request: Action


class ReportResponse(Record):
    reports: list[SavedReport] = Field(default_factory=list)
    deleted: ReportId | None = None
    resolved_analysis: AnalysisOptions | None = None
    resolved_revision: int | None = None
    resolved_query: QueryRequest | None = None

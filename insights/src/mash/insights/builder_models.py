"""Version-one analytical builder requests and discovery records."""

from __future__ import annotations

import math
from typing import Annotated, Literal

from pydantic import Field, field_validator, model_validator

from .builder_expressions import Arithmetic, Dimension, Filter, Name, TimeBucket
from .models import Limits, Query, QueryScope, Record

Grain = Literal["chats", "messages", "turns", "tool_calls", "sessions"]
AggregateOp = Literal[
    "count", "count_distinct", "sum", "mean", "min", "max", "percentile"
]


class Measure(Record):
    name: Name
    alias: Name | None = None
    filter: Filter | None = None


class Aggregate(Record):
    op: AggregateOp
    field: Name | None = None
    alias: Name
    percentile: Annotated[float, Field(ge=0, le=1)] | None = None
    filter: Filter | None = None

    @model_validator(mode="after")
    def operation(self) -> Aggregate:
        if self.op != "count" and self.field is None:
            raise ValueError("This aggregation requires a field.")
        if (self.op == "percentile") != (self.percentile is not None):
            raise ValueError("Only percentile aggregations require a percentile.")
        return self


class Calculation(Record):
    alias: Name
    expression: Arithmetic


class Order(Record):
    field: Name
    direction: Literal["asc", "desc"] = "asc"


class SessionOptions(Record):
    idle_minutes: Annotated[float, Field(gt=0)] = 30.0

    @field_validator("idle_minutes")
    @classmethod
    def bounded_seconds(cls, value: float) -> float:
        if not math.isfinite(value * 60):
            raise ValueError("Session threshold must produce finite seconds.")
        return value


class EvidenceOptions(Record):
    limit: Annotated[int, Field(ge=1, le=100_000)] = 100
    measures: list[Name] = Field(default_factory=list)


class BuilderSpec(Record):
    version: Literal[1] = 1
    nodes: list[str] | None = None
    selection: QueryScope | None = None
    limits: Limits = Field(default_factory=Limits)
    grain: Grain | None = None
    measures: list[Measure] = Field(default_factory=list)
    aggregates: list[Aggregate] = Field(default_factory=list)
    select: list[Name] = Field(default_factory=list)
    group_by: list[Dimension] = Field(default_factory=list)
    filter: Filter | None = None
    having: Filter | None = None
    calculations: list[Calculation] = Field(default_factory=list)
    order_by: list[Order] = Field(default_factory=list)
    limit: Annotated[int, Field(ge=1, le=100_000)] | None = None
    session: SessionOptions | None = None
    evidence: EvidenceOptions | None = None

    def validate_ready(self) -> None:
        """Check request completeness before starting the configured Mash process."""
        if not self.measures and self.grain is None:
            raise ValueError("Choose a named measure or an explicit row grain.")
        if not (self.measures or self.aggregates or self.select):
            raise ValueError("Choose measures, aggregations or fields to select.")


class Advice(Record):
    code: str
    message: str


class ResolvedMeasure(Record):
    name: str | None
    alias: str
    unit: str
    description: str


class Inspection(Record):
    version: Literal[1]
    query: Query
    grain: Grain
    measures: list[ResolvedMeasure]
    advice: list[Advice]


class FieldDefinition(Record):
    name: str
    kind: Literal["text", "boolean", "integer", "number", "timestamp"]
    grains: list[Grain]
    unit: str
    description: str


class MeasureDefinition(Record):
    name: str
    grain: Grain
    unit: str
    description: str
    missing_data: str


class Example(Record):
    question: str
    request: BuilderSpec


class BuilderCatalog(Record):
    version: Literal[1]
    grains: list[Grain]
    fields: list[FieldDefinition]
    measures: list[MeasureDefinition]
    aggregate_ops: list[AggregateOp]
    filter_ops: list[str]
    time_buckets: list[TimeBucket]
    advice: list[Advice]
    examples: list[Example]


class CatalogRequest(Record):
    operation: Literal["builder_catalog"] = "builder_catalog"


class InspectRequest(BuilderSpec):
    operation: Literal["builder_inspect"] = "builder_inspect"

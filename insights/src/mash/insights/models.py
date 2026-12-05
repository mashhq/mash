"""Versioned records shared by the SDK and the process protocol."""

import math
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field, field_validator

Scalar = str | int | float | bool | None


def validate_parameters(values: dict[str, Scalar]) -> dict[str, Scalar]:
    for value in values.values():
        if isinstance(value, int) and not -(2**63) <= value < 2**63:
            raise ValueError("Integer parameters must fit signed 64-bit values.")
        if isinstance(value, float) and not math.isfinite(value):
            raise ValueError("Numeric parameters must be finite.")
    return values


class Record(BaseModel):
    model_config = ConfigDict(extra="forbid", strict=True, allow_inf_nan=False)


class Source(Record):
    id: str
    node: str
    revision: int
    record_revision: str
    schema_version: int
    coverage: Literal["complete", "partial", "unknown"] = "unknown"


class Chat(Record):
    source_id: str
    id: str
    agent: str
    title: str | None = None
    project: str | None = None
    repository: str | None = None
    started_at: int | None = None
    updated_at: int | None = None
    is_subagent: bool = False


class Message(Record):
    source_id: str
    id: str
    chat_id: str
    turn_id: str | None = None
    ordinal: int
    role: str
    content: str
    dialogue_text: str | None = None
    created_at: int | None = None


class Turn(Record):
    source_id: str
    id: str
    chat_id: str
    boundary: str
    closed: bool
    created_at: int | None = None
    updated_at: int | None = None


class Memory(Record):
    source_id: str
    id: str
    kind: str
    scope: str
    revision: int
    body: str
    recorded_at: int


class Evidence(Record):
    source_id: str
    record_id: str
    revision: int
    chat_id: str
    message_id: str
    quote: str


class Snapshot(Record):
    format_version: Literal[1] = 1
    snapshot_id: str
    sources: list[Source]
    chats: list[Chat] = Field(default_factory=list)
    messages: list[Message] = Field(default_factory=list)
    turns: list[Turn] = Field(default_factory=list)
    memories: list[Memory] = Field(default_factory=list)
    evidence: list[Evidence] = Field(default_factory=list)


class Limits(Record):
    max_rows: Annotated[int, Field(ge=1, le=100_000)] = 1000
    max_bytes: Annotated[int, Field(ge=1024, le=16_000_000)] = 1_000_000
    timeout_ms: Annotated[int, Field(ge=1, le=120_000)] = 10_000


class ChartSpec(Record):
    type: Literal[
        "bar",
        "line",
        "scatter",
        "heatmap",
        "stacked_bar",
        "stacked_area",
        "wordcloud",
        "range_bar",
    ]
    x: Annotated[str, Field(min_length=1, max_length=256)]
    y: Annotated[str, Field(min_length=1, max_length=256)]
    x_end: Annotated[str, Field(min_length=1, max_length=256)] | None = None
    color: Annotated[str, Field(min_length=1, max_length=256)] | None = None
    color_domain: Annotated[list[str], Field(max_length=100)] | None = None
    title: Annotated[str, Field(max_length=1000)] | None = None
    facet: Annotated[str, Field(min_length=1, max_length=256)] | None = None
    layout: Literal["regions"] | None = None


class Column(Record):
    name: str
    type: str


class Provenance(Record):
    snapshot_id: str
    sources: list[Source]
    sql: str
    parameters: dict[str, Scalar]
    executed_at: str


class QueryRequest(Record):
    operation: Literal["query"]
    snapshot: Snapshot
    sql: Annotated[str, Field(min_length=1, max_length=100_000)]
    parameters: dict[str, Scalar] = Field(default_factory=dict)
    limits: Limits = Field(default_factory=Limits)
    chart: ChartSpec | None = None

    @field_validator("parameters")
    @classmethod
    def bounded_parameters(cls, value: dict[str, Scalar]) -> dict[str, Scalar]:
        return validate_parameters(value)


class SchemaRequest(Record):
    operation: Literal["schema"]


Request = Annotated[QueryRequest | SchemaRequest, Field(discriminator="operation")]


class Error(Record):
    code: str
    message: str


class Failure(Record):
    ok: Literal[False] = False
    error: Error

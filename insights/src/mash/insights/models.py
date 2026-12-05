"""Versioned records shared by the SDK and the process protocol."""

import math
from typing import Annotated, Literal

from pydantic import BaseModel, ConfigDict, Field, field_validator, model_validator

Scalar = str | int | float | bool | None
TableName = Literal[
    "sources", "chats", "messages", "turns", "tool_calls", "memories", "evidence"
]
ALL_TABLES: frozenset[TableName] = frozenset(
    {"sources", "chats", "messages", "turns", "tool_calls", "memories", "evidence"}
)


def validate_parameters(values: dict[str, Scalar]) -> dict[str, Scalar]:
    for value in values.values():
        if isinstance(value, int) and not -(2**63) <= value < 2**63:
            raise ValueError("Integer parameters must fit signed 64-bit values.")
        if isinstance(value, float) and not math.isfinite(value):
            raise ValueError("Numeric parameters must be finite.")
    return values


class Record(BaseModel):
    model_config = ConfigDict(extra="forbid", strict=True, allow_inf_nan=False)


class ChatRef(Record):
    source_id: str
    chat_id: str


class TurnRef(ChatRef):
    turn_id: str


class SnapshotScope(Record):
    """Canonical selection with inclusive start/exclusive end in epoch milliseconds."""

    chats: list[ChatRef] | None = None
    turns: list[TurnRef] | None = None
    start: int | None = None
    end: int | None = None
    projects: list[str] | None = None
    agents: list[str] | None = None
    sources: list[str] | None = None
    exclude_subagents: bool = False

    @model_validator(mode="after")
    def selection(self):
        if self.chats is not None and self.turns is not None:
            raise ValueError("Choose chats or turns, not both.")
        if self.start is not None and self.end is not None and self.start >= self.end:
            raise ValueError("The end must follow the start.")
        return self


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
    model_id: str | None = None
    requested_model_id: str | None = None


class ToolExecution(Record):
    status: str | None = None
    duration_ms: Annotated[int, Field(ge=0, le=2**64 - 1)] | None = None
    started_at_ms: int | None = None
    completed_at_ms: int | None = None
    duration_source: Literal["provider", "execution_boundaries"] | None = None


class ToolCall(Record):
    source_id: str
    id: str
    chat_id: str
    turn_id: str | None = None
    call_id: str | None = None
    tool_name: str | None = None
    tool_kind: str | None = None
    call_message_id: str | None = None
    result_message_id: str | None = None
    status: str | None = None
    duration_ms: Annotated[int, Field(ge=0, le=2**64 - 1)] | None = None
    started_at: int | None = None
    completed_at: int | None = None
    duration_source: Literal["provider", "execution_boundaries"] | None = None
    duration_message_id: str | None = None
    pairing_status: Literal["paired", "call_only", "result_only", "ambiguous"]
    duration_status: Literal["measured", "missing", "ambiguous"]
    call_execution: ToolExecution | None = None
    result_execution: ToolExecution | None = None

    @model_validator(mode="after")
    def measured_duration(self):
        measured = self.duration_status == "measured"
        fields = (self.duration_ms, self.duration_source, self.duration_message_id)
        if measured and any(value is None for value in fields):
            raise ValueError("Measured tools require duration and source evidence.")
        if not measured and any(value is not None for value in fields):
            raise ValueError("Unknown tool durations must remain absent.")
        if self.call_message_id is None and self.call_execution is not None:
            raise ValueError("Call execution requires its source message.")
        if self.result_message_id is None and self.result_execution is not None:
            raise ValueError("Result execution requires its source message.")
        return self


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
    tool_calls: list[ToolCall] = Field(default_factory=list)
    turns: list[Turn] = Field(default_factory=list)
    memories: list[Memory] = Field(default_factory=list)
    evidence: list[Evidence] = Field(default_factory=list)
    scope: SnapshotScope | None = None
    excluded_undated_messages: Annotated[int, Field(ge=0)] = 0
    loaded_tables: list[TableName] | None = None

    def available_tables(self) -> frozenset[TableName]:
        return (
            ALL_TABLES if self.loaded_tables is None else frozenset(self.loaded_tables)
        )


class ReadPlan(Record):
    tables: list[TableName]
    selection: SnapshotScope | None = None

    @field_validator("tables")
    @classmethod
    def canonical_tables(cls, tables: list[TableName]) -> list[TableName]:
        return sorted(set(tables) | {"sources"})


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
        "pie",
        "donut",
        "histogram",
    ]
    x: Annotated[str, Field(min_length=1, max_length=256)]
    y: Annotated[str, Field(min_length=1, max_length=256)] | None = None
    x_end: Annotated[str, Field(min_length=1, max_length=256)] | None = None
    color: Annotated[str, Field(min_length=1, max_length=256)] | None = None
    color_domain: Annotated[list[str], Field(max_length=100)] | None = None
    title: Annotated[str, Field(max_length=1000)] | None = None
    facet: Annotated[str, Field(min_length=1, max_length=256)] | None = None
    layout: Literal["regions"] | None = None
    orientation: Literal["vertical", "horizontal"] = "vertical"
    tooltip: Annotated[list[str], Field(max_length=32)] | None = None
    bins: Annotated[list[float], Field(min_length=2, max_length=201)] | None = None
    overflow: bool = False
    normalize: Literal["within_color"] | None = None
    x_title: Annotated[str, Field(max_length=256)] | None = None
    y_title: Annotated[str, Field(max_length=256)] | None = None


class Column(Record):
    name: str
    type: str


class Provenance(Record):
    snapshot_id: str
    sources: list[Source]
    sql: str
    parameters: dict[str, Scalar]
    executed_at: str
    scope: SnapshotScope | None = None
    excluded_undated_messages: Annotated[int, Field(ge=0)] = 0


class QueryRequest(Record):
    operation: Literal["query"]
    snapshot: Snapshot
    sql: Annotated[str, Field(min_length=1, max_length=100_000)]
    parameters: dict[str, Scalar] = Field(default_factory=dict)
    limits: Limits = Field(default_factory=Limits)
    chart: ChartSpec | None = None
    selection: SnapshotScope | None = None

    @field_validator("parameters")
    @classmethod
    def bounded_parameters(cls, value: dict[str, Scalar]) -> dict[str, Scalar]:
        return validate_parameters(value)


class SchemaRequest(Record):
    operation: Literal["schema"]


class PlanRequest(Record):
    operation: Literal["plan"]
    sql: Annotated[str, Field(min_length=1, max_length=100_000)]
    parameters: dict[str, Scalar] = Field(default_factory=dict)
    selection: SnapshotScope | None = None
    limits: Limits = Field(default_factory=Limits)

    @field_validator("parameters")
    @classmethod
    def bounded_parameters(cls, value: dict[str, Scalar]) -> dict[str, Scalar]:
        return validate_parameters(value)


Request = Annotated[
    QueryRequest | SchemaRequest | PlanRequest, Field(discriminator="operation")
]


class Error(Record):
    code: str
    message: str


class Failure(Record):
    ok: Literal[False] = False
    error: Error

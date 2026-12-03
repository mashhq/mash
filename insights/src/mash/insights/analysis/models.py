"""Versioned selections and provenance for canonical dialogue analysis."""

from __future__ import annotations

from datetime import datetime
from typing import Annotated, Literal

from pydantic import Field, field_validator, model_validator

from ..models import Record, Snapshot, Source


class ChatRef(Record):
    source_id: str
    chat_id: str


class TurnRef(ChatRef):
    turn_id: str


class UnitRef(ChatRef):
    turn_id: str | None = None


class AnalysisScope(Record):
    chats: tuple[ChatRef, ...] | None = None
    turns: tuple[TurnRef, ...] | None = None
    start: datetime | None = None
    end: datetime | None = None
    projects: tuple[str, ...] | None = None
    agents: tuple[str, ...] | None = None
    sources: tuple[str, ...] | None = None

    @field_validator("start", "end")
    @classmethod
    def aware(cls, value: datetime | None) -> datetime | None:
        if value is not None and value.utcoffset() is None:
            raise ValueError("Analysis dates must include a time zone.")
        return value

    @model_validator(mode="after")
    def selection(self) -> AnalysisScope:
        if self.chats is not None and self.turns is not None:
            raise ValueError("Choose chats or turns, not both.")
        if self.start is not None and self.end is not None and self.start >= self.end:
            raise ValueError("The end must follow the start.")
        return self


class LocalEmbeddings(Record):
    recipe: Literal["configured"] = "configured"
    device: Literal["auto", "cpu"] = "auto"


class AnalysisLimits(Record):
    max_units: Annotated[int, Field(ge=1, le=100_000)] = 10_000
    max_text_bytes: Annotated[int, Field(ge=1, le=64_000_000)] = 8_000_000
    timeout_ms: Annotated[int, Field(ge=1, le=120_000)] = 120_000
    max_response_bytes: Annotated[int, Field(ge=1024, le=16_000_000)] = 1_000_000


class AnalysisOptions(Record):
    action: Literal["preview", "prepare", "topics", "clusters"]
    unit: Literal["chat", "turn"] = "chat"
    text: Literal["user", "dialogue"] = "user"
    selection: AnalysisScope = Field(default_factory=AnalysisScope)
    sample_size: Annotated[int, Field(ge=1, le=100_000)] | None = None
    seed: Annotated[int, Field(ge=0, le=2**32 - 1)] = 0
    limits: AnalysisLimits = Field(default_factory=AnalysisLimits)
    topic_count: Annotated[int, Field(ge=1, le=50)] = 8
    group_count: Annotated[int, Field(ge=1, le=50)] | Literal["auto"] = "auto"
    embeddings: LocalEmbeddings = Field(default_factory=LocalEmbeddings)

    @model_validator(mode="after")
    def turn_units(self) -> AnalysisOptions:
        if self.selection.turns is not None and self.unit != "turn":
            raise ValueError("Selecting turns requires turn analysis.")
        return self


class AnalysisCoverage(Record):
    selected_units: int
    empty_units: int
    eligible_units: int
    sampled_out_units: int
    attempted_units: int
    unusable_units: int = 0
    analysed_units: int = 0
    unknown_time_messages: int = 0
    selected_messages: int = 0
    text_bytes: int = 0
    sampled: bool = False


class PreviewFields(Record):
    snapshot_id: str
    unit: Literal["chat", "turn"]
    text: Literal["user", "dialogue"]
    coverage: AnalysisCoverage
    sources: list[Source]


class AnalysisPreview(PreviewFields):
    kind: Literal["preview"] = "preview"


class PreparedUnit(Record):
    ref: UnitRef
    title: str
    content: str
    fingerprint: str
    timestamps: list[int]
    first_message_id: str | None = None


class PreparedAnalysis(PreviewFields):
    kind: Literal["prepare"] = "prepare"
    units: list[PreparedUnit]


class EmbeddingVector(Record):
    fingerprint: str
    values: list[float]


class EmbeddingBatch(Record):
    vectors: list[EmbeddingVector]
    recipe: str
    device: str
    model: str
    dimensions: Annotated[int, Field(ge=1, le=65536)]


class AnalysisRequest(Record):
    operation: Literal["analysis"]
    snapshot: Snapshot
    request: AnalysisOptions
    embedding_batch: EmbeddingBatch | None = None


class AnalysisProvenance(Record):
    operation: Literal["topics", "clusters"]
    snapshot_id: str
    sources: list[Source]
    executed_at: str
    run_id: str
    request: AnalysisOptions
    input_fingerprint: str
    algorithm: str
    software: dict[str, str]
    recipe: str = "canonical-dialogue-v1;ordered-messages;no-tool-content"
    embedding_recipe: str | None = None
    embedding_model: str | None = None
    device: str = "cpu"
    precision: str = "float64"


class Member(Record):
    ref: UnitRef
    title: str
    timestamps: list[int]
    first_message_id: str | None = None
    weight: float | None = None
    cluster_id: str | None = None
    ungrouped_reason: Literal["density_noise"] | None = None
    x: float | None = None
    y: float | None = None


class MemberPage(Record):
    run_id: str
    members: list[Member]
    next_cursor: str | None = None


class TopicTerm(Record):
    term: Annotated[str, Field(min_length=1)]
    weight: Annotated[float, Field(gt=0, le=1)]


class Topic(Record):
    id: str
    label: str
    label_method: Literal["keywords"] = "keywords"
    keywords: list[str]
    terms: Annotated[list[TopicTerm], Field(max_length=25)] = Field(
        default_factory=list
    )
    weighted_units: float
    representative_units: list[UnitRef]


class Cluster(Record):
    id: str
    label: str
    label_method: Literal["keywords"] = "keywords"
    keywords: list[str]
    unit_count: int
    representative_units: list[UnitRef]

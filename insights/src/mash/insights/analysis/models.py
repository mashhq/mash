"""Versioned selections and provenance for canonical dialogue analysis."""

from __future__ import annotations

from datetime import datetime
from typing import Annotated, Literal
from zoneinfo import ZoneInfo

from pydantic import Field, field_validator, model_validator

from ..errors import AnalyticsError
from ..models import ChatRef, Dataset, QueryScope, Record, Source, TurnRef
from .controls import AnalysisControls, AnalysisPresentation, TimelineOptions
from .days import UTC_ZONE, known_zone


class UnitRef(ChatRef):
    turn_id: str | None = None


class AnalysisScope(Record):
    chats: tuple[ChatRef, ...] | None = None
    turns: tuple[TurnRef, ...] | None = None
    start: datetime | None = None
    end: datetime | None = None
    projects: tuple[str, ...] | None = None
    agents: tuple[str, ...] | None = None
    exporters: tuple[str, ...] | None = None
    sources: tuple[str, ...] | None = None
    exclude_subagents: bool = False
    # Chats under any of these topics; the service selects them.
    topics: tuple[str, ...] | None = None
    # Chats whose choices name any of these subjects; the service selects them.
    subjects: tuple[str, ...] | None = None

    @field_validator(
        "chats",
        "turns",
        "projects",
        "agents",
        "exporters",
        "sources",
        "topics",
        "subjects",
        mode="before",
    )
    @classmethod
    def sequences(cls, value: object) -> object:
        return tuple(value) if isinstance(value, list) else value

    @field_validator("start", "end", mode="before")
    @classmethod
    def iso_dates(cls, value: object) -> object:
        if isinstance(value, str):
            return datetime.fromisoformat(value)
        return value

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
    topic_count: Annotated[int, Field(ge=1, le=50)] | Literal["auto"] = 8
    group_count: Annotated[int, Field(ge=1, le=50)] | Literal["auto"] = "auto"
    embeddings: LocalEmbeddings = Field(default_factory=LocalEmbeddings)
    controls: AnalysisControls = Field(default_factory=AnalysisControls)
    timeline: TimelineOptions | None = None
    time_zone: Annotated[str, Field(min_length=1, max_length=128)] | None = None
    """The IANA zone dated evidence is binned in: theme days, timeline bins.

    None counts UTC days, which every request stored before zones existed
    meant; the dashboard sends the home zone (`[analytics] time_zone`).
    """

    @field_validator("time_zone")
    @classmethod
    def known_time_zone(cls, value: str | None) -> str | None:
        return None if value is None else known_zone(value)

    @property
    def zone(self) -> ZoneInfo:
        return UTC_ZONE if self.time_zone is None else ZoneInfo(self.time_zone)

    @model_validator(mode="after")
    def turn_units(self) -> AnalysisOptions:
        if self.timeline is not None and self.action != "topics":
            raise ValueError("Project timelines require topic analysis.")
        if self.controls.acknowledgement_mode == "context" and self.unit != "turn":
            raise ValueError("Acknowledgement context requires turn analysis.")
        if (
            self.topic_count == "auto"
            and self.controls.topic_algorithm != "bertopic"
            and not self.controls.categories
        ):
            raise ValueError("Automatic topic count requires BERTopic.")
        if self.selection.turns is not None and self.unit != "turn":
            raise ValueError("Selecting turns requires turn analysis.")
        if self.action == "clusters":
            controls = self.controls
            if controls.categories:
                raise ValueError("Categories require topic analysis.")
            if controls.cluster_algorithm == "hdbscan" and self.group_count != "auto":
                raise ValueError("HDBSCAN requires automatic group count.")
            if controls.cluster_algorithm == "semantic" and self.group_count != "auto":
                raise ValueError("Semantic density requires automatic group count.")
            if controls.cluster_algorithm == "kmeans" and self.group_count == "auto":
                raise ValueError("KMeans requires a fixed group count.")
            if self.group_count != "auto" and (
                controls.min_cluster_size is not None
                or controls.min_samples is not None
            ):
                raise ValueError("Density parameters apply only to HDBSCAN.")
        return self

    def uses_retired_topic_model(self) -> bool:
        return (
            self.action == "topics"
            and not self.controls.categories
            and self.controls.topic_algorithm in {"nmf", "lda"}
        )

    def refuse_retired_topic_model(self) -> None:
        """Keep old definitions readable without executing or reinterpreting them."""
        if self.uses_retired_topic_model():
            raise AnalyticsError(
                "invalid_options",
                "NMF and LDA topic fitting has been retired. "
                "Existing saved results remain readable.",
            )

    def needs_embeddings(self) -> bool:
        return self.action in {"topics", "clusters"} and (
            self.action == "clusters"
            or self.controls.topic_algorithm == "bertopic"
            or self.controls.focus is not None
            or bool(self.controls.categories)
        )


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
    subagent_excluded_units: int = 0
    cleaned_empty_units: int = 0
    acknowledgement_excluded_units: int = 0
    focus_excluded_units: int = 0
    unclassified_units: int = 0
    acknowledgement_excluded_units: int = 0


class PreparationChanges(Record):
    removed_paths: int = 0
    removed_terms: int = 0
    repeated_paragraphs: int = 0
    affected_units: int = 0
    runtime_notices: Annotated[int, Field(ge=0, le=2**64 - 1)] = 0
    acknowledgement_messages: Annotated[int, Field(ge=0, le=2**64 - 1)] = 0
    contextualized_units: Annotated[int, Field(ge=0, le=2**64 - 1)] = 0
    context_unavailable_units: Annotated[int, Field(ge=0, le=2**64 - 1)] = 0


class PreviewFields(Record):
    source_revision: str
    unit: Literal["chat", "turn"]
    text: Literal["user", "dialogue"]
    coverage: AnalysisCoverage
    sources: list[Source]
    warnings: list[str] = Field(default_factory=list)
    scope: QueryScope | None = None
    excluded_undated_messages: Annotated[int, Field(ge=0)] = 0
    excluded_automated_messages: Annotated[int, Field(ge=0)] = 0
    preparation_changes: PreparationChanges = Field(default_factory=PreparationChanges)


class AnalysisPreview(PreviewFields):
    kind: Literal["preview"] = "preview"


class PreparedUnit(Record):
    ref: UnitRef
    title: str
    content: str
    fingerprint: str
    timestamps: list[int]
    first_message_id: str | None = None
    project: str | None = None
    context_refs: list[UnitRef] = Field(default_factory=list)


class Guidance(Record):
    key: str
    content: str
    fingerprint: str


class PreparedAnalysis(PreviewFields):
    kind: Literal["prepare"] = "prepare"
    units: list[PreparedUnit]
    guidance: list[Guidance] = Field(default_factory=list)
    acknowledgement_excluded: list[PreparedUnit] = Field(default_factory=list)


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
    dataset: Dataset
    request: AnalysisOptions
    embedding_batch: EmbeddingBatch | None = None


class TopicMerge(Record):
    parent_run_id: str
    topic_ids: list[str]
    merged_topic_id: str
    label: str
    score_aggregation: Literal["sum", "maximum"]
    term_aggregation: Literal["support_weighted_stored_terms"] = (
        "support_weighted_stored_terms"
    )


class AnalysisProvenance(Record):
    operation: Literal["topics", "clusters"]
    source_revision: str
    sources: list[Source]
    scope: QueryScope | None = None
    excluded_undated_messages: Annotated[int, Field(ge=0)] = 0
    excluded_automated_messages: Annotated[int, Field(ge=0)] = 0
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
    presentation: AnalysisPresentation = Field(default_factory=AnalysisPresentation)
    topic_merges: list[TopicMerge] = Field(default_factory=list)


class Member(Record):
    ref: UnitRef
    title: str
    timestamps: list[int]
    first_message_id: str | None = None
    project: str | None = None
    project_known: bool = False
    context_refs: list[UnitRef] = Field(default_factory=list)
    weight: float | None = None
    cluster_id: str | None = None
    ungrouped_reason: (
        Literal["density_noise", "insufficient_units", "insufficient_variation"] | None
    ) = None
    x: float | None = None
    y: float | None = None


class MemberPage(Record):
    run_id: str
    members: list[Member]
    next_cursor: str | None = None


class ScoredMember(Record):
    member: Member
    similarity: Annotated[float, Field(ge=-1, le=1)]


class QualificationResult(Record):
    status: Literal["qualified", "excluded"]
    chats: int
    days: int
    projects: int
    projects_complete: bool = True
    units: int
    threshold: Annotated[float, Field(ge=0, le=1)]
    reasons: list[Literal["min_chats", "min_days", "min_projects", "min_units"]]


class Projection(Record):
    method: Literal["pca", "tsne", "umap"] = "pca"
    seed: int = 0
    perplexity: float | None = None
    fitted: bool = True
    reason: Literal["insufficient_units", "insufficient_variation"] | None = None


class TopicTerm(Record):
    term: Annotated[str, Field(min_length=1)]
    weight: Annotated[float, Field(gt=0, le=1)]


class Topic(Record):
    id: str
    label: str
    label_method: Literal["keywords", "supplied"] = "keywords"
    keywords: list[str]
    terms: Annotated[list[TopicTerm], Field(max_length=25)] = Field(
        default_factory=list
    )
    weighted_units: float | None
    representative_units: list[UnitRef]
    matched_units: int | None = None
    signature: str | None = None
    qualification: QualificationResult | None = None
    term_basis: Literal["model", "merged_stored_terms"] = "model"


class Cluster(Record):
    id: str
    label: str
    label_method: Literal["keywords"] = "keywords"
    keywords: list[str]
    unit_count: int
    representative_units: list[UnitRef]
    signature: str | None = None

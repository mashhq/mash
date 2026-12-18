"""Bounded controls shared by interactive analysis and saved definitions."""

from typing import Annotated, Any, Literal, Self
from unicodedata import category

from pydantic import Field, field_validator, model_validator

from ..models import Record

Term = Annotated[str, Field(min_length=1, max_length=200)]
Similarity = Annotated[float, Field(ge=0, le=1)]


def nonblank(value: str) -> str:
    if not value.strip():
        raise ValueError("Provide nonblank text.")
    return value


def identifier(value: str) -> str:
    nonblank(value)
    if any(category(char) == "Cc" for char in value):
        raise ValueError("Identifiers cannot contain control characters.")
    return value


class SemanticFocus(Record):
    description: Annotated[str, Field(min_length=1, max_length=4000)]
    min_similarity: Similarity = 0.35

    _description = field_validator("description")(nonblank)


class AnalysisCategory(Record):
    id: Annotated[str, Field(min_length=1, max_length=128)]
    name: Term
    description: Annotated[str, Field(min_length=1, max_length=4000)]
    examples: Annotated[
        list[Annotated[str, Field(min_length=1, max_length=2000)]], Field(max_length=20)
    ] = Field(default_factory=list)

    _text = field_validator("name", "description")(nonblank)
    _id = field_validator("id")(identifier)

    @field_validator("examples")
    @classmethod
    def example_text(cls, values: list[str]) -> list[str]:
        for value in values:
            nonblank(value)
        return values


class TopicQualification(Record):
    min_units: Annotated[int, Field(ge=1, le=100_000)] = 1
    min_chats: Annotated[int, Field(ge=1, le=100_000)] = 1
    min_days: Annotated[int, Field(ge=0, le=100_000)] = 0
    min_projects: Annotated[int, Field(ge=0, le=100_000)] = 0
    min_weight: Similarity = 0.0


class AnalysisControls(Record):
    topic_algorithm: Literal["nmf", "lda", "bertopic"] = Field(
        default="nmf",
        description=(
            "NMF/LDA and the absent-field NMF default are historical decode "
            "vocabulary. Fitting is retired; supplied categories take precedence."
        ),
    )
    cluster_algorithm: Literal["auto", "hdbscan", "kmeans", "semantic"] = "auto"
    min_cluster_size: Annotated[int, Field(ge=2, le=100_000)] | None = None
    min_samples: Annotated[int, Field(ge=1, le=100_000)] | None = None
    projection: Literal["pca", "tsne", "umap"] = "pca"
    exclude_subagents: bool = False
    exclude_repeated_paragraphs: bool = False
    exclude_runtime_notices: bool = False
    acknowledgement_mode: Literal["keep", "exclude", "context"] = "keep"
    exclude_terms: Annotated[list[Term], Field(max_length=100)] = Field(
        default_factory=list
    )
    exclude_paths: bool = False
    label_exclude_terms: Annotated[list[Term], Field(max_length=100)] = Field(
        default_factory=list
    )
    label_exclude_paths: bool = False
    keyword_diversity: Similarity = Field(
        default=0.0,
        description=(
            "Lexical keyword diversity from 0 (weight order) to 1 (token novelty). "
            "Reranks displayed terms using token-overlap MMR after label exclusions. "
            "Preserves fitted assignments and original term weights."
        ),
    )
    focus: SemanticFocus | None = None
    categories: Annotated[list[AnalysisCategory], Field(max_length=50)] = Field(
        default_factory=list
    )
    category_threshold: Similarity = 0.35
    qualification: TopicQualification = Field(default_factory=TopicQualification)

    @field_validator("exclude_terms", "label_exclude_terms")
    @classmethod
    def term_text(cls, values: list[str]) -> list[str]:
        for value in values:
            nonblank(value)
        return values

    @model_validator(mode="after")
    def unique_categories(self):
        if len({category.id for category in self.categories}) != len(self.categories):
            raise ValueError("Category IDs must be unique.")
        return self

    @classmethod
    def cleaned(cls, **fields: Any) -> Self:
        """Controls the SDK applies when a call supplies none.

        They remove runtime notices, paragraphs repeated across three or more
        chats (plugin and instruction boilerplate) and standalone
        acknowledgements. The field defaults stay off, so a stored request that
        predates these switches keeps its original meaning.
        """
        return cls.model_validate(
            {
                "exclude_runtime_notices": True,
                "exclude_repeated_paragraphs": True,
                "acknowledgement_mode": "exclude",
                **fields,
            }
        )


class DisplayLabel(Record):
    signature: Annotated[str, Field(min_length=1, max_length=256)]
    label: Term

    _text = field_validator("signature", "label")(nonblank)


class WordColor(Record):
    term: Term
    color: Annotated[
        str, Field(min_length=7, max_length=7, pattern=r"^#[0-9A-Fa-f]{6}$")
    ]

    _term = field_validator("term")(nonblank)


class TimelineOptions(Record):
    """Phase thresholds per date bin.

    These field defaults keep the meaning of stored requests. New SDK timelines
    start stricter: three supporting units and twice an even topic share
    (`even_share_threshold`), so a theme that merely holds its part of every
    period does not form a phase.
    """

    interval: Literal["day", "week", "month"] = "week"
    min_share: Annotated[float, Field(ge=0, le=1, allow_inf_nan=False)] = 0.15
    min_units: Annotated[int, Field(ge=1, le=100_000)] = 1


SDK_TIMELINE_MIN_UNITS = 3


def even_share_threshold(topic_count: int | Literal["auto"]) -> float:
    """Twice an even share of the requested themes; 0.25 when automatic."""
    return 0.25 if topic_count == "auto" else min(1.0, 2 / topic_count)


class AnalysisPresentation(Record):
    show_ungrouped: bool = True
    show_excluded: bool = False
    labels: Annotated[list[DisplayLabel], Field(max_length=100)] = Field(
        default_factory=list
    )
    wordcloud_color_mode: Literal["single", "multicolor"] = "single"
    word_colors: Annotated[list[WordColor], Field(max_length=100)] = Field(
        default_factory=list
    )

    @model_validator(mode="after")
    def unique_labels(self):
        if len({entry.signature for entry in self.labels}) != len(self.labels):
            raise ValueError("Display label signatures must be unique.")
        if len({entry.term for entry in self.word_colors}) != len(self.word_colors):
            raise ValueError("Word color terms must be unique.")
        return self

    def label(self, signature: str | None, measured: str) -> str:
        return next(
            (entry.label for entry in self.labels if entry.signature == signature),
            measured,
        )

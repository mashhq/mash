"""Full reports compose typed sections; saved charts remain single analyses."""

from __future__ import annotations

import hashlib
from datetime import date
from typing import Annotated, Literal

import orjson
from pydantic import Field, field_validator, model_validator

from ..errors import AnalyticsError
from ..models import Record
from ..reflection.models import Period
from .document_scope import CalendarMonth, DateRange, Scope
from .models import Definition as ChartDefinition
from .models import ReportId

SectionId = Annotated[str, Field(pattern=r"^[a-z][a-z0-9_-]{0,63}$")]
Builtin = Literal[
    "summary",
    "numbers",
    "activity",
    "chat_map",
    "topics",
    "priorities",
    "observations",
    "projects",
    "friction",
    "automations",
    "questions",
    "time_pattern",
    "memories",
    "leaned_on",
]


class BuiltinSection(Record):
    type: Literal["builtin"] = "builtin"
    id: SectionId
    kind: Builtin
    enabled: bool = True
    width: Literal["normal", "wide"] = "normal"


class ChartSection(Record):
    """Keep the chosen chart definition so later edits do not change a report."""

    type: Literal["chart"] = "chart"
    id: SectionId
    chart_id: ReportId
    chart_revision: Annotated[int, Field(ge=1)]
    definition: ChartDefinition
    enabled: bool = True
    width: Literal["normal", "wide"] = "normal"


class QuestionSection(Record):
    """Reusable question wording with report filters and a chosen time range."""

    type: Literal["question"] = "question"
    id: SectionId
    question: Annotated[str, Field(min_length=1, max_length=500)]
    period: Literal["report", "all_history"] = Field(
        default="report", exclude_if=lambda value: value == "report"
    )
    enabled: bool = True
    width: Literal["normal", "wide"] = "normal"

    @model_validator(mode="before")
    @classmethod
    def discard_retired_plan(cls, value: object) -> object:
        # Older saved reports and clients carry these fields. Drop only these
        # known fields; unrelated unknown input must still fail validation.
        if isinstance(value, dict):
            return {
                key: item
                for key, item in value.items()
                if key not in {"plan", "planned_at"}
            }
        return value

    @field_validator("question")
    @classmethod
    def asked(cls, value: str) -> str:
        if not value.strip():
            raise ValueError("Write the question.")
        return value


Section = Annotated[
    BuiltinSection | ChartSection | QuestionSection, Field(discriminator="type")
]


def require_question_periods(definition: Definition, accepted: bool) -> None:
    """Never send a new question scope to a reader that would lose it."""
    if not accepted and any(
        isinstance(section, QuestionSection) and section.period == "all_history"
        for section in definition.sections
    ):
        raise AnalyticsError(
            "upgrade_required",
            "This report uses all-history questions. Update Mash on this computer "
            "to read or edit it; its saved definition has not changed.",
        )


def month_sections() -> list[Section]:
    kinds: list[Builtin] = [
        "summary",
        "numbers",
        "topics",
        "chat_map",
        "priorities",
        "observations",
        "projects",
        "memories",
        "leaned_on",
        "friction",
        "automations",
        "questions",
        "time_pattern",
        "activity",
    ]
    return [BuiltinSection(id=kind, kind=kind) for kind in kinds]


class Definition(Record):
    name: Annotated[str, Field(min_length=1, max_length=160)]
    scope: Scope = Field(default_factory=Scope)
    period: DateRange = Field(default_factory=CalendarMonth)
    time_zone: str
    sections: Annotated[list[Section], Field(min_length=1, max_length=40)] = Field(
        default_factory=month_sections
    )

    @field_validator("name")
    @classmethod
    def named(cls, value: str) -> str:
        if not value.strip():
            raise ValueError("Give the report a name.")
        return value

    @field_validator("time_zone")
    @classmethod
    def known_zone(cls, value: str) -> str:
        return ChartDefinition.known_time_zone(value)

    @model_validator(mode="after")
    def unique_sections(self) -> Definition:
        if len({section.id for section in self.sections}) != len(self.sections):
            raise ValueError("Every report section needs its own identifier.")
        kinds = [s.kind for s in self.sections if isinstance(s, BuiltinSection)]
        if len(set(kinds)) != len(kinds):
            raise ValueError("Include a built-in report section only once.")
        if not any(section.enabled for section in self.sections):
            raise ValueError("Include at least one report section.")
        return self

    def scope_key(self, period: Period) -> str:
        """History scope identity, independent of title, contents and layout."""
        identity = [self.scope.model_dump(mode="json"), list(period.identity())]
        return hashlib.sha256(
            orjson.dumps(identity, option=orjson.OPT_SORT_KEYS)
        ).hexdigest()


class SavedDocument(Record):
    format_version: Literal[1] = 1
    id: ReportId
    revision: Annotated[int, Field(ge=1)]
    created_at: str
    updated_at: str
    definition: Definition


class MonthPreset(Record):
    """The built-in report, identified by its local calendar month and zone."""

    month: date
    time_zone: str

    @field_validator("month")
    @classmethod
    def first_day(cls, value: date) -> date:
        if value.day != 1:
            raise ValueError("A calendar month is named by its first day.")
        return value

    @field_validator("time_zone")
    @classmethod
    def known_zone(cls, value: str) -> str:
        return ChartDefinition.known_time_zone(value)


class PreparedDocument(Record):
    """One revision and resolved period shared by every section of a run."""

    report: SavedDocument
    period: Period
    scope_key: Annotated[str, Field(pattern=r"^[0-9a-f]{64}$")]
    preset: MonthPreset | None = None

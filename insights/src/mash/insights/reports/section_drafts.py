"""Independent written sections use the reflection's evidence checks and counts.

Only the selected section is requested from the writer. Metadata comes from
Mash, and an empty envelope lets the existing validators check that section
without asking the model to invent the rest of a report.
"""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import Field

from ..errors import AnalyticsError
from ..models import Record
from ..reflection import sections, writeup
from ..reflection.history import PeriodHistory
from ..reflection.models import Period, ReflectionContext
from ..reflection.writeup_models import (
    AreaWriteup,
    Automation,
    Friction,
    Generator,
    Observation,
    ProjectHabits,
    Question,
    ReflectionWriteup,
    TopicWriteup,
)


class Summary(Record):
    kind: Literal["summary"]
    headline: str
    summary: str


class Topics(Record):
    kind: Literal["topics"]
    topics: list[TopicWriteup]


class Priorities(Record):
    kind: Literal["priorities"]
    areas: list[AreaWriteup]


class Observations(Record):
    kind: Literal["observations"]
    observations: list[Observation]


class Projects(Record):
    kind: Literal["projects"]
    projects: list[ProjectHabits]


class Frictions(Record):
    kind: Literal["friction"]
    frictions: list[Friction]


class Automations(Record):
    kind: Literal["automations"]
    automations: list[Automation]


class Questions(Record):
    kind: Literal["questions"]
    questions: list[Question]


class TimePattern(Record):
    kind: Literal["time_pattern"]
    time_pattern: str | None
    time_pattern_icon: str | None = None


Draft = Annotated[
    Summary
    | Topics
    | Priorities
    | Observations
    | Projects
    | Frictions
    | Automations
    | Questions
    | TimePattern,
    Field(discriminator="kind"),
]


class Provenance(Record):
    period: Period
    source_revision: str
    generated_by: Generator
    generated_at: str


def split(saved: ReflectionWriteup) -> list[Draft]:
    """Keep every written field when moving an existing month into sections."""
    return [
        Summary(kind="summary", headline=saved.headline, summary=saved.summary),
        Topics(kind="topics", topics=saved.topics),
        Priorities(kind="priorities", areas=saved.areas),
        Observations(kind="observations", observations=saved.observations),
        Projects(kind="projects", projects=saved.projects),
        Frictions(kind="friction", frictions=saved.frictions),
        Automations(kind="automations", automations=saved.automations),
        Questions(kind="questions", questions=saved.questions),
        TimePattern(
            kind="time_pattern",
            time_pattern=saved.time_pattern,
            time_pattern_icon=saved.time_pattern_icon,
        ),
    ]


def checked(
    draft: Draft,
    provenance: Provenance,
    history: PeriodHistory,
    facts: ReflectionContext,
) -> Draft:
    """Reject foreign citations and replace model-supplied counts with measurements."""
    if provenance.generated_by.via != "mashy":
        raise AnalyticsError("invalid_writeup", "Report sections are written by Mashy.")
    if provenance.source_revision != history.dataset.source_revision:
        raise AnalyticsError(
            "invalid_writeup", "The section's history revision changed."
        )
    envelope = as_writeup(draft, provenance)
    values = draft.model_dump(exclude={"kind"})
    field = {"priorities": "areas", "friction": "frictions"}.get(draft.kind, draft.kind)
    writeup.validate(
        envelope, history.period, history, facts, fields=frozenset({field})
    )
    measured = sections.with_counts(writeup.with_shares(envelope, history), facts)
    if isinstance(draft, Priorities):
        measured.areas = sections.area_shares(
            envelope,
            history,
            project_names=[project.name for project in facts.projects],
        )
    return type(draft).model_validate(
        {"kind": draft.kind, **measured.model_dump(include=set(values))}
    )


def as_writeup(draft: Draft, provenance: Provenance) -> ReflectionWriteup:
    """Use shared citation walkers without inventing other written sections."""
    envelope = ReflectionWriteup(
        **provenance.model_dump(),
        headline="",
        summary="",
        topics=[],
        areas=[],
        observations=[],
        projects=[],
        frictions=[],
        automations=[],
        questions=[],
    )
    return ReflectionWriteup.model_validate(
        {
            **envelope.model_dump(),
            **draft.model_dump(exclude={"kind"}),
        }
    )

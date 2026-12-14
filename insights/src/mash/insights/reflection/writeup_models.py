"""The writeup a model writes about a period, and the requests that carry it.

A model names topics, tags areas, cites messages and proposes changes; Mash
fills in every number (topic and area shares, how often a repeat was typed).
Lengths, counts and citations are checked in ``writeup.py`` and
``sections.py`` so each rejection names the field it concerns; these models
fix the shape. Format 2 added areas, per-project habits, friction with its
fixes and automations, and retired the single suggestion; a format 1 writeup
is no longer served (see ``reports/reflections.py``).
"""

from __future__ import annotations

from typing import Annotated, Literal, get_args

from pydantic import Field, model_validator

from ..models import ChatRef, Dataset, Record
from ..reports.document_scope import Scope
from .memory import MemoryRows
from .models import InterruptedChat, MessageRef, Period, ReflectionContext

# What a chat's work attended to, beyond its subject. A writer tags each chat
# with up to two; Mash counts each area's share of the period's chats. The
# list is documented in docs/insights.md and Mashy's instructions
# (crates/mash-dash/src/insights/reflection/model.rs).
Area = Literal[
    "ui_ux",
    "performance",
    "reliability",
    "code_quality",
    "testing",
    "docs",
    "tooling_deploy",
    "security_privacy",
    "product_strategy",
    "data_research",
    "communication",
]
AREAS: tuple[str, ...] = get_args(Area)


class Generator(Record):
    via: Literal["agent", "mashy"]
    agent: str | None = None
    model: str | None = None


class TopicWriteup(Record):
    name: str
    description: str
    # One of ``icons.ICONS``, what the item is about; none is drawn by fallback.
    icon: str | None = None
    chats: list[ChatRef]
    # Mash's count: the topic's chats as a fraction of the period's chats.
    # Any value a writer sends is replaced.
    share: float | None = None


class ProjectShare(Record):
    """An area's share of one project's chats, counted by Mash."""

    name: str
    share: float
    chats: int


class AreaWriteup(Record):
    area: Area
    chats: list[ChatRef]
    # Mash's counts: the area's chats as a fraction of the period's chats,
    # and of each project's (the projects the writeup's habits name).
    share: float | None = None
    projects: list[ProjectShare] = Field(default_factory=list)


class Quote(MessageRef):
    quote: str


class Observation(Record):
    title: str
    detail: str
    # One of ``icons.ICONS``, what the item is about; none is drawn by fallback.
    icon: str | None = None
    evidence: list[Quote]


class ProjectHabits(Record):
    """Tendencies in one of the context's projects, cited from its own chats."""

    repository: str
    tendencies: list[Observation]


class MemoryAction(Record):
    kind: Literal["memory"]
    statement: str


class SkillAction(Record):
    kind: Literal["skill"]
    name: str
    body: str


class AgentsMdAction(Record):
    kind: Literal["agents_md"]
    path: str
    diff: str


Action = Annotated[
    MemoryAction | SkillAction | AgentsMdAction, Field(discriminator="kind")
]


class Fix(Record):
    title: str
    detail: str
    # One of ``icons.ICONS``, what the item is about; none is drawn by fallback.
    icon: str | None = None
    actions: list[Action] = Field(default_factory=list)


class Friction(Record):
    """Something that keeps slowing the work, and how to get around it."""

    title: str
    detail: str
    # One of ``icons.ICONS``, what the item is about; none is drawn by fallback.
    icon: str | None = None
    evidence: list[Quote]
    fix: Fix


class RepeatSource(Record):
    """The repeat an automation rests on: the context's item numbered ``n`` from 1."""

    kind: Literal["instruction", "similar"]
    n: Annotated[int, Field(ge=1)]


class AutomationDraft(Record):
    kind: Literal["agents_md_rule", "skill", "hook", "script", "memory"]
    title: str
    detail: str
    # The rule, skill, hook, script or note itself, for the person to adapt.
    draft: str


class Automation(Record):
    """Something the person keeps asking for, and a way to stop asking."""

    based_on: RepeatSource
    # The writer's paraphrase of what is asked.
    instruction: str
    # One of ``icons.ICONS``, what the item is about; none is drawn by fallback.
    icon: str | None = None
    # Mash's counts from the repeat it rests on; a writer's values are replaced.
    times: int = 0
    chats: int = 0
    evidence: list[Quote]
    automation: AutomationDraft


class Question(Record):
    text: str
    prompt: str
    # One of ``icons.ICONS``, what the item is about; none is drawn by fallback.
    icon: str | None = None


class ReflectionWriteup(Record):
    kind: Literal["reflection"] = "reflection"
    format_version: Literal[2] = 2
    period: Period
    source_revision: str
    generated_by: Generator
    generated_at: str
    headline: str
    summary: str
    topics: list[TopicWriteup]
    areas: list[AreaWriteup]
    observations: list[Observation]
    projects: list[ProjectHabits]
    frictions: list[Friction]
    automations: list[Automation]
    questions: list[Question]
    time_pattern: str | None = None
    time_pattern_icon: str | None = None


# The service's fingerprint of a period's history: opaque, bounded text.
Fingerprint = Annotated[str, Field(min_length=1, max_length=512)]


# The most candidate prompts a decision service is asked to judge in one
# period; ``[decisions] max_prompts_per_month`` is at most this.
MAX_SCORED_PROMPTS = 12_000


# Names what a decision service read of one prompt (``Candidate.input``).
ScoredInput = Annotated[str, Field(min_length=1, max_length=128)]


class PromptScore(Record):
    ref: MessageRef
    score: Annotated[float, Field(ge=0, le=1)]
    # What the service read when it gave the score, so a prompt that reads
    # differently now is judged again. Absent from scores kept before it
    # existed, which stand for whatever the prompt reads now.
    input: ScoredInput | None = None


class Pushback(Record):
    """A decision service's scores for the period's candidate prompts.

    The dashboard scores the candidates ``reflection_prompts`` named and sends
    them with the reflection; ``friction.py`` counts those at or above the
    threshold. Sent with a reflection, ``scores`` holds only the prompts
    judged this time, which join the period's kept scores by the same scorer;
    kept, it holds them all, and ``input_tokens`` what they cost together.
    ``skipped`` is set, with no new scores, when the period had more
    candidates than the configured bound.
    """

    service: Literal["typesafe"]
    model: Annotated[str, Field(min_length=1, max_length=200)]
    scorer: Annotated[str, Field(min_length=1, max_length=128)]
    threshold: Annotated[float, Field(ge=0, le=1)]
    input_tokens: Annotated[int, Field(ge=0)]
    scores: Annotated[list[PromptScore], Field(max_length=MAX_SCORED_PROMPTS)]
    skipped: Literal["too_many_prompts"] | None = None


class ScopedReflection(Record):
    nodes: list[str] | None = None
    scope: Scope | None = None

    @model_validator(mode="after")
    def matching_machines(self) -> ScopedReflection:
        if self.scope is not None:
            nodes = sorted(set(self.nodes)) if self.nodes is not None else None
            if nodes != self.scope.nodes:
                raise ValueError("Report scope and reflection machines must match.")
            self.nodes = nodes
        return self


class ReflectionRequest(ScopedReflection):
    operation: Literal["reflection"]
    dataset: Dataset
    period: Period
    interruptions: list[InterruptedChat] | None = None
    # Present to validate and keep a writeup; absent to read the period.
    writeup: ReflectionWriteup | None = None
    # The fingerprint of the history in ``dataset``, when Mash has one: the
    # facts are kept under it, to be served while it is unchanged.
    fingerprint: Fingerprint | None = None
    # A decision service's scores, when Mashy is writing the month with one;
    # absent, the friction kept for the same history is kept, if any.
    pushback: Pushback | None = None
    # The period's memory rows, when the service has the memory views.
    memory: MemoryRows | None = None


class ReflectionPromptsRequest(ScopedReflection):
    """The period's candidate prompts for a decision service (``friction.py``)."""

    operation: Literal["reflection_prompts"]
    dataset: Dataset
    period: Period
    limit: Annotated[int, Field(ge=1, le=MAX_SCORED_PROMPTS)]
    # The scorer about to judge them: candidates whose kept score by it
    # still stands are left out. Absent, every candidate is named.
    scorer: Annotated[str, Field(min_length=1, max_length=128)] | None = None


class CandidatePrompt(Record):
    ref: MessageRef
    # The end of the agent's message before the prompt, and the prompt's
    # opening: all the service reads.
    agent_said: str
    person_wrote: str
    # Names these two texts; sent back with the score.
    input: ScoredInput


class ReflectionPromptsResult(Record):
    kind: Literal["reflection_prompts_result"] = "reflection_prompts_result"
    # Candidates in the period; ``candidates`` is empty when this exceeds
    # the request's limit, and otherwise holds those still to be judged.
    prompts: int
    candidates: list[CandidatePrompt]
    # Kept scores that still stand, and kept scores that no longer do: their
    # prompt left the period, reads differently, or another scorer gave them.
    reused: int = 0
    dropped: int = 0


class ReflectionFactsRequest(ScopedReflection):
    """Serve the period's kept facts if they were measured on this history.

    Answers the reflection, or nothing when the period must be read again.
    """

    operation: Literal["reflection_facts"]
    period: Period
    fingerprint: Fingerprint


class ReflectionForgetRequest(Record):
    """Chats or memory records just forgotten: remove the kept copies holding them.

    Each is named by ID alone, whichever machine of the group holds it, so a
    writeup naming another machine's chat or record with the same ID goes too.
    """

    operation: Literal["reflection_forget"]
    chat_ids: Annotated[
        list[Annotated[str, Field(min_length=1, max_length=512)]],
        Field(max_length=1000),
    ] = Field(default_factory=list)
    record_ids: Annotated[
        list[Annotated[str, Field(min_length=1, max_length=512)]],
        Field(max_length=1000),
    ] = Field(default_factory=list)

    @model_validator(mode="after")
    def names_something(self) -> ReflectionForgetRequest:
        if not self.chat_ids and not self.record_ids:
            raise ValueError("Name a forgotten chat or record.")
        return self


class ReflectionForgetResult(Record):
    kind: Literal["reflection_forget_result"] = "reflection_forget_result"
    # Writeups and facts copies deleted.
    removed: int


WriteupState = Literal["none", "current", "stale"]
StaleReason = Literal["history_changed"]


class ReflectionResult(Record):
    kind: Literal["reflection_result"] = "reflection_result"
    context: ReflectionContext
    writeup: ReflectionWriteup | None
    writeup_state: WriteupState
    stale_reason: StaleReason | None = None
    saved_at: str | None = None

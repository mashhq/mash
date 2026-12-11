"""The facts of a reflection: the period it reads and what Mash measures in it.

Mash computes every number and share in ``ReflectionContext``; a model only
names topics, tags areas and cites messages in the writeup
(``writeup_models.py``), whose lengths, counts and citations are checked in
``writeup.py`` and ``sections.py``.
"""

from __future__ import annotations

import math
from datetime import UTC, datetime, timedelta
from typing import Annotated, Literal
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError

from pydantic import (
    Field,
    SerializerFunctionWrapHandler,
    model_serializer,
    model_validator,
)

from ..models import ChatRef, Record, Source
from .memory import MemoryFacts

# A reflection reads one period's dialogue whole; a year is the longest.
MAX_PERIOD_DAYS = 366

Weekday = Literal[
    "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"
]


def parse_instant(value: str, field: str) -> datetime:
    try:
        instant = datetime.fromisoformat(value)
    except ValueError as error:
        raise ValueError(f"{field} must be an RFC 3339 timestamp.") from error
    if instant.utcoffset() is None:
        raise ValueError(f"{field} must include a time zone offset.")
    return instant


def offset_fingerprint(zone: ZoneInfo, start: datetime, end: datetime) -> str:
    """The zone's UTC offset at each whole hour from ``start`` until ``end``.

    Written as runs, ``seconds@hour`` where the offset changes, so a month
    without a change is one entry. A period spans at most 366 days, so at most
    8,784 hours are read. The dashboard keys its writings by the same rule.
    """
    runs: list[str] = []
    previous: int | None = None
    hours = math.ceil((end - start) / timedelta(hours=1))
    for hour in range(hours):
        offset = (start + timedelta(hours=hour)).astimezone(zone).utcoffset()
        seconds = int(offset.total_seconds()) if offset is not None else 0
        if seconds != previous:
            runs.append(f"{seconds}@{hour}")
            previous = seconds
    return ";".join(runs)


class Period(Record):
    """Inclusive start, exclusive end, and the zone that local days are read in."""

    start: str
    end: str
    time_zone: str

    @model_validator(mode="after")
    def bounded(self) -> Period:
        start = parse_instant(self.start, "start")
        end = parse_instant(self.end, "end")
        if end <= start:
            raise ValueError("The period end must follow its start.")
        if end - start > timedelta(days=MAX_PERIOD_DAYS):
            raise ValueError(f"A period spans at most {MAX_PERIOD_DAYS} days.")
        try:
            ZoneInfo(self.time_zone)
        except (ValueError, ZoneInfoNotFoundError) as error:
            raise ValueError("Choose a known IANA time zone.") from error
        return self

    @property
    def zone(self) -> ZoneInfo:
        return ZoneInfo(self.time_zone)

    def identity(self) -> tuple[str, str, str]:
        """The period's instants in UTC and its zone's offsets, however written.

        ``2026-11-01T00:00:00+01:00`` and ``2026-10-31T23:00:00.000Z`` name
        one start, so a writeup saved with one is found when asked with the
        other. The zone counts by its offsets over the period, not its name:
        ``Asia/Saigon`` and ``Asia/Ho_Chi_Minh`` read the same local days, as do
        two zones that keep the same clock for the whole period.
        """
        start = parse_instant(self.start, "start").astimezone(UTC)
        end = parse_instant(self.end, "end").astimezone(UTC)
        return (
            start.isoformat(),
            end.isoformat(),
            offset_fingerprint(self.zone, start, end),
        )

    def same_as(self, other: Period) -> bool:
        return self.identity() == other.identity()

    def bounds_ms(self) -> tuple[int, int]:
        start = parse_instant(self.start, "start")
        end = parse_instant(self.end, "end")
        return int(start.timestamp() * 1000), int(end.timestamp() * 1000)


class MessageRef(ChatRef):
    message_id: str


class ReadSummary(Record):
    chats: int
    agents: list[str]
    machines: list[str]


class Numbers(Record):
    busiest_weekday: Weekday | None
    peak_hour: Annotated[int, Field(ge=0, le=23)] | None
    days_active: int
    days_in_period: int
    prompts: int
    automated_messages_excluded: int
    copied_prompts_excluded: int


class RepositoryShare(Record):
    name: str
    share: float
    chats: int
    prompts: int


class AgentShare(Record):
    agent: str
    share: float
    chats: int
    prompts: int


class MachineShare(Record):
    node: str
    share: float
    chats: int
    prompts: int


class SignalCount(Record):
    prompts: int
    chats: int


class FrictionPrompt(Record):
    """A prompt the decision service judged pushback, with its score."""

    ref: MessageRef
    score: Annotated[float, Field(ge=0, le=1)]
    text: str
    truncated: bool = False


class FrictionFacts(Record):
    """Pushback in chats a person began, as a decision service judged it.

    ``prompts_scored`` counts the prompts judged; ``pushback`` those at or
    above ``threshold``, and the chats holding them. ``sample`` holds the
    highest-scored of those for a writer to cite. See ``friction.py``.
    """

    service: Literal["typesafe"]
    model: str
    # Names the scorer (service, model, question, threshold): scores by
    # another are measured again.
    scorer: str
    threshold: float
    prompts_scored: int
    input_tokens: int
    pushback: SignalCount
    sample: list[FrictionPrompt]


# Why a period carries no friction counts: no decision service scored it
# (``[decisions]`` is not configured, or the month was not written with it),
# or it had more prompts than the configured bound.
FrictionUnmeasured = Literal["not_scored", "too_many_prompts"]


class ContextChat(Record):
    ref: ChatRef
    title: str
    first_prompt: str
    repository: str | None
    agent: str
    machine: str
    prompts: int
    started_at: str | None
    # How the chat began: a person in the agent's app, or a program or another
    # agent running it headless. Null when the history does not record it.
    # Prompts of headless chats are left out of the sample and the repeated
    # instructions.
    started: Literal["interactive", "headless"] | None = None
    # Cheap clustering is not available yet; the field stays for the contract.
    cluster: str | None = None
    # Interruption markers in the chat; null when the service did not count them.
    interruptions: int | None = None
    # Its prompts judged pushback (``friction.py``); null in a headless chat
    # or when friction was not measured.
    pushback: int | None = None


class RepeatedInstruction(Record):
    """One line typed in several independent lines of work."""

    text: str
    # Independent lineages it was typed in, and times typed afresh in all.
    chats: int
    times: int
    messages: list[MessageRef]


class SimilarInstruction(Record):
    """Lines that say nearly the same thing in different words (``similar.py``)."""

    # The wording typed most often, the earliest on a tie.
    text: str
    variants: int
    chats: int
    times: int
    messages: list[MessageRef]


class RepeatedCommand(Record):
    command: str
    chats: int
    messages: list[MessageRef]


class SampleMessage(Record):
    ref: MessageRef
    role: Literal["user", "assistant"]
    text: str
    truncated: bool = False


class Interruptions(Record):
    count: int
    chats: int


class Project(Record):
    """One of the period's largest repositories, with its own habits' facts.

    ``interruptions`` is null when the service did not count them.
    """

    name: str
    chats: int
    # Chats a person began here: not started headless.
    person_chats: int
    prompts: int
    share: float
    interruptions: Interruptions | None
    # Prompts judged pushback here; null when friction was not measured.
    pushback: SignalCount | None


class LateSessions(Record):
    after_hour: int
    before_hour: int
    sessions: int
    top_repository: str | None


class ReflectionCoverage(Record):
    sources: list[Source]
    warnings: list[str] = Field(default_factory=list)
    chats_in_period: int
    chats_listed: int
    subagent_chats_excluded: int
    undated_messages: int
    messages_read: int
    sample_messages: int


class ReflectionContext(Record):
    kind: Literal["reflection_context"] = "reflection_context"
    format_version: Literal[2] = 2
    period: Period
    source_revision: str
    # Changes only when the period's own dialogue changes; see fingerprint().
    history_fingerprint: str
    coverage: ReflectionCoverage
    read: ReadSummary
    numbers: Numbers
    repositories: list[RepositoryShare]
    agents: list[AgentShare]
    machines: list[MachineShare]
    chats: list[ContextChat]
    repeated_instructions: list[RepeatedInstruction]
    similar_instructions: list[SimilarInstruction]
    # Always empty: see ``context.py``. Kept so the contract can carry them.
    repeated_commands: list[RepeatedCommand]
    interruptions: Interruptions | None
    # Null when no decision service scored the period; then
    # ``friction_unmeasured`` says why.
    friction: FrictionFacts | None
    friction_unmeasured: FrictionUnmeasured | None = None
    projects: list[Project]
    late_sessions: LateSessions
    sample: list[SampleMessage]
    # Memory saved and changed in the period (``memory.py``); null when the
    # service sent no memory rows.
    memory: MemoryFacts | None = None

    @model_serializer(mode="wrap")
    def without_unread_memory(self, handler: SerializerFunctionWrapHandler) -> dict:
        """Leave ``memory`` out when unread: an earlier Mash refuses the field.

        Only a Mash that knows the field sends memory rows, so only it is
        answered with one.
        """
        written = handler(self)
        if written.get("memory") is None:
            written.pop("memory", None)
        return written


class InterruptedChat(ChatRef):
    """Interruption markers in one chat, counted by the service for the period.

    A text selection leaves these agent-written markers out of the dataset.
    """

    count: Annotated[int, Field(ge=1)]

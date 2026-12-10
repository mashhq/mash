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

from pydantic import Field, model_validator

from ..models import ChatRef, Record, Source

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


# after_interruption and re_ask are structural; phrase_match is an
# English-only heuristic (``friction.py``).
Signal = Literal["after_interruption", "re_ask", "phrase_match"]


class SignalCount(Record):
    prompts: int
    chats: int


class FrictionCounts(Record):
    """Friction signals in chats a person began; see ``friction.py``.

    ``after_interruption`` is null when interruptions were not counted.
    ``phrase_matches`` is a heuristic: English phrases a correction opens
    with, never the headline count.
    """

    after_interruption: SignalCount | None
    re_asks: SignalCount
    phrase_matches: SignalCount


class FrictionPrompt(Record):
    ref: MessageRef
    signals: list[Signal]
    text: str
    truncated: bool = False


class FrictionFacts(FrictionCounts):
    """The period's signals, with a bounded sample of the prompts for a writer.

    ``prompts_read`` counts the prompts the signals were looked for in.
    """

    prompts_read: int
    sample: list[FrictionPrompt]


class ChatFriction(Record):
    after_interruption: int | None
    re_asks: int
    phrase_matches: int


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
    # Its friction signals (``friction.py``); null in a headless chat.
    friction: ChatFriction | None = None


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
    friction: FrictionCounts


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
    friction: FrictionFacts
    projects: list[Project]
    late_sessions: LateSessions
    sample: list[SampleMessage]


class InterruptedChat(ChatRef):
    """Interruption markers in one chat, counted by the service for the period.

    A text selection leaves these agent-written markers out of the dataset.
    """

    count: Annotated[int, Field(ge=1)]
    # Where the markers are, by message ordinal. A host that does not send
    # them leaves the prompts after interruptions uncounted (null).
    ordinals: Annotated[list[int], Field(max_length=10_000)] = Field(
        default_factory=list
    )


# The service's fingerprint of a period's history: opaque, bounded text.
Fingerprint = Annotated[str, Field(min_length=1, max_length=512)]


class ReflectionRequest(Record):
    operation: Literal["reflection"]
    dataset: Dataset
    period: Period
    nodes: list[str] | None = None
    interruptions: list[InterruptedChat] | None = None
    # Present to validate and keep a writeup; absent to read the period.
    writeup: ReflectionWriteup | None = None
    # The fingerprint of the history in ``dataset``, when Mash has one: the
    # facts are kept under it, to be served while it is unchanged.
    fingerprint: Fingerprint | None = None


class ReflectionFactsRequest(Record):
    """Serve the period's kept facts if they were measured on this history.

    Answers the reflection, or nothing when the period must be read again.
    """

    operation: Literal["reflection_facts"]
    period: Period
    nodes: list[str] | None = None
    fingerprint: Fingerprint


class ReflectionForgetRequest(Record):
    """Chats just forgotten: remove every kept reflection copy that may hold them.

    Chats are named by ID alone, whichever machine of the group holds them, so
    a writeup naming another machine's chat with the same ID goes too.
    """

    operation: Literal["reflection_forget"]
    chat_ids: Annotated[
        list[Annotated[str, Field(min_length=1, max_length=512)]],
        Field(min_length=1, max_length=1000),
    ]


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

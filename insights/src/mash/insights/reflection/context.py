"""Deterministic facts for a reflection: counts, shares, chats and a bounded sample.

Every list is capped so the context stays small enough for a model to read in
one request; the caps are below. Shares are fractions of the period's prompts,
rounded to four places. A prompt a fork or resume copied from another chat
(see ``lineage.py``) is counted once, in the chat it was first typed in; a
chat of only copies is still read and listed, with no prompts of its own.
A chat a program or another agent started headless counts like any other,
but its prompts stay out of the sample, the repeated and similar
instructions, the friction counts and the projects' habits. Friction is
counted only from a decision service's scores (``friction.py``); without
them ``friction`` is null and ``friction_unmeasured`` says why. Memory
saved and changed in the period is counted from the rows the service sends
(``memory.py``).
Text is the service's masked text, cut, never altered.

Commands the person keeps asking agents to run are not counted: tool rows
carry a tool's name and kind, not its command, which lives in tool payloads
a dialogue selection does not carry (grouping them in the service took most
of a minute a month), and commands typed in prompts did not repeat across
three lineages in November 2026. ``repeated_commands`` stays empty.
"""

from __future__ import annotations

from collections import Counter
from collections.abc import Callable
from datetime import datetime, time, timedelta

from ..models import Chat, ChatRef
from .friction import Candidate, candidates, pushback
from .history import ChatKey, PeriodHistory, Prompt
from .lineage import lineage
from .memory import MemoryRows
from .memory import facts as memory_facts
from .models import (
    AgentShare,
    ContextChat,
    InterruptedChat,
    Interruptions,
    LateSessions,
    MachineShare,
    Numbers,
    ReadSummary,
    ReflectionContext,
    ReflectionCoverage,
    RepeatedInstruction,
    RepositoryShare,
    Weekday,
)
from .projects import projects
from .repeats import repeated_instructions
from .sample import sample
from .similar import similar_instructions
from .writeup_models import Pushback

MAX_CHATS = 300
MAX_REPOSITORIES = 12
MAX_MACHINES = 20
MAX_FIRST_PROMPT_CHARACTERS = 280
MAX_TITLE_CHARACTERS = 160
# Local hours [LATE_AFTER, LATE_BEFORE) count as late.
LATE_AFTER = 0
LATE_BEFORE = 5
WEEKDAYS: tuple[Weekday, ...] = (
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
)


def scorable(history: PeriodHistory) -> list[Candidate]:
    """The period's candidate prompts for a decision service."""
    copied = lineage(history.prompts)
    return candidates(
        history,
        history.prompts_by_chat(),
        set(copied.copies),
        {key for key, chat in history.chats.items() if chat.started != "headless"},
    )


def build(
    history: PeriodHistory,
    interruptions: list[InterruptedChat] | None,
    scores: Pushback | None = None,
    memory: MemoryRows | None = None,
) -> ReflectionContext:
    dataset = history.dataset
    by_chat = history.prompts_by_chat()
    copied = lineage(history.prompts)
    typed = [prompt for prompt in history.prompts if not copied.is_copy(prompt.message)]
    own: dict[ChatKey, list[Prompt]] = {
        key: [prompt for prompt in prompts if not copied.is_copy(prompt.message)]
        for key, prompts in by_chat.items()
    }
    total = len(typed)
    listed = sorted(
        history.chats,
        key=lambda key: (-len(own[key]), first_time(by_chat[key]), key),
    )[:MAX_CHATS]
    # A program or another agent opened these chats: they count as chats and
    # belong in topics, but their prompts are weak evidence of the person's
    # habits, so the sample and the repeated instructions leave them out.
    headless = {
        key for key, chat in history.chats.items() if chat.started == "headless"
    }
    person = history.chats.keys() - headless
    interrupted_by_chat = per_chat(history, interruptions)
    friction = None
    pushback_by_chat: dict[ChatKey, int] | None = None
    if scores is not None and scores.skipped is None:
        friction, pushback_by_chat = pushback(
            candidates(history, by_chat, set(copied.copies), person), scores
        )
    samples = sample(
        history,
        by_chat,
        [key for key in listed if key not in headless],
        copied,
        lambda key: repository_of(history, history.chats[key]),
    )
    person_prompts = [
        prompt
        for prompt in history.prompts
        if (prompt.message.source_id, prompt.message.chat_id) not in headless
    ]
    repeats: list[RepeatedInstruction] = repeated_instructions(person_prompts, copied)
    return ReflectionContext(
        period=history.period,
        source_revision=dataset.source_revision,
        history_fingerprint=history.fingerprint(),
        coverage=ReflectionCoverage(
            sources=dataset.sources,
            warnings=list(dataset.warnings),
            chats_in_period=len(history.chats),
            chats_listed=len(listed),
            subagent_chats_excluded=history.subagent_chats_excluded,
            undated_messages=history.undated_messages,
            messages_read=len(history.messages),
            sample_messages=len(samples),
        ),
        read=ReadSummary(
            chats=len(history.chats),
            agents=sorted({chat.agent for chat in history.chats.values()}),
            machines=sorted({machine(history, key) for key in history.chats}),
        ),
        numbers=numbers(history, typed, len(history.prompts) - total),
        repositories=[
            RepositoryShare(
                name=name, share=share(prompts, total), chats=chats, prompts=prompts
            )
            for name, chats, prompts in tally(history, own, repository_of)[
                :MAX_REPOSITORIES
            ]
        ],
        agents=[
            AgentShare(
                agent=name, share=share(prompts, total), chats=chats, prompts=prompts
            )
            for name, chats, prompts in tally(history, own, lambda _, chat: chat.agent)
        ],
        machines=[
            MachineShare(
                node=name, share=share(prompts, total), chats=chats, prompts=prompts
            )
            for name, chats, prompts in tally(history, own, machine_of)[:MAX_MACHINES]
        ],
        chats=[
            context_chat(history, key, by_chat[key], len(own[key])).model_copy(
                update={
                    "interruptions": None
                    if interrupted_by_chat is None
                    else interrupted_by_chat.get(key, 0),
                    "pushback": None
                    if pushback_by_chat is None or key not in person
                    else pushback_by_chat.get(key, 0),
                }
            )
            for key in listed
        ],
        repeated_instructions=repeats,
        similar_instructions=similar_instructions(person_prompts, copied),
        repeated_commands=[],
        interruptions=interrupted(interrupted_by_chat),
        friction=friction,
        friction_unmeasured=None
        if friction is not None
        else "too_many_prompts"
        if scores is not None
        else "not_scored",
        projects=projects(
            own,
            person,
            lambda key: repository_of(history, history.chats[key]),
            interrupted_by_chat,
            pushback_by_chat,
            total,
        ),
        late_sessions=late_sessions(history, own),
        sample=samples,
        memory=memory_facts(memory, history.period),
    )


def share(part: int, whole: int) -> float:
    return round(part / whole, 4) if whole else 0.0


def first_time(prompts: list[Prompt]) -> int:
    return min(prompt.message.created_at or 0 for prompt in prompts)


def machine(history: PeriodHistory, key: ChatKey) -> str:
    return history.nodes.get(key[0], key[0])


def machine_of(history: PeriodHistory, chat: Chat) -> str | None:
    return machine(history, (chat.source_id, chat.id))


def display_name(value: str | None) -> str | None:
    """The last part of a repository address or project path: "billing-api".

    Forks and worktrees of one repository share a name, which is how a person
    thinks of them.
    """
    if not value:
        return None
    name = value.rstrip("/\\").replace("\\", "/").rsplit("/", 1)[-1]
    name = name.removesuffix(".git")
    return name or None


def repository_of(history: PeriodHistory, chat: Chat) -> str | None:
    if chat.project_key is not None and chat.project_name is not None:
        keys = {
            other.project_key
            for other in history.chats.values()
            if other.project_name == chat.project_name
        }
        # Two distinct projects can have the same display name. The writing
        # contract uses labels, so disambiguate those labels with their keys.
        if len(keys) > 1:
            return f"{chat.project_name} ({chat.project_key})"
        return chat.project_name
    return display_name(chat.repository) or display_name(chat.project)


def tally(
    history: PeriodHistory,
    by_chat: dict[ChatKey, list[Prompt]],
    name: Callable[[PeriodHistory, Chat], str | None],
) -> list[tuple[str, int, int]]:
    """Chats and prompts per name, most prompts first; unnamed chats are left out."""
    chats: Counter[str] = Counter()
    prompts: Counter[str] = Counter()
    for key, chat in history.chats.items():
        label = name(history, chat)
        if label is None:
            continue
        chats[label] += 1
        prompts[label] += len(by_chat[key])
    return sorted(
        ((label, chats[label], prompts[label]) for label in chats),
        key=lambda row: (-row[2], -row[1], row[0]),
    )


def numbers(history: PeriodHistory, prompts: list[Prompt], copies: int) -> Numbers:
    weekdays = Counter(prompt.local.weekday() for prompt in prompts)
    hours = Counter(prompt.local.hour for prompt in prompts)
    zone = history.period.zone
    start, end = history.period.bounds_ms()
    first = datetime.fromtimestamp(start / 1000, zone).date()
    last = (datetime.fromtimestamp(end / 1000, zone) - timedelta(microseconds=1)).date()
    return Numbers(
        # Ties go to the earlier day or hour, so the same history reads the same.
        busiest_weekday=WEEKDAYS[min(weekdays, key=lambda day: (-weekdays[day], day))]
        if weekdays
        else None,
        peak_hour=min(hours, key=lambda hour: (-hours[hour], hour)) if hours else None,
        days_active=len({prompt.local.date() for prompt in prompts}),
        days_in_period=(last - first).days + 1,
        prompts=len(prompts),
        automated_messages_excluded=history.dataset.excluded_automated_messages,
        copied_prompts_excluded=copies,
    )


def clip(text: str, limit: int) -> str:
    return text if len(text) <= limit else text[:limit]


def context_chat(
    history: PeriodHistory, key: ChatKey, prompts: list[Prompt], typed: int
) -> ContextChat:
    """A chat's row: its opening as shown, copied or not; ``typed`` prompts its own."""
    chat = history.chats[key]
    first = min(prompts, key=lambda prompt: prompt.message.created_at or 0)
    started = chat.started_at if chat.started_at is not None else first_time(prompts)
    return ContextChat(
        ref=ChatRef(source_id=key[0], chat_id=key[1]),
        title=clip(chat.title or chat.id, MAX_TITLE_CHARACTERS),
        first_prompt=clip(first.text, MAX_FIRST_PROMPT_CHARACTERS),
        repository=repository_of(history, chat),
        agent=chat.agent,
        machine=machine(history, key),
        prompts=typed,
        started_at=datetime.fromtimestamp(
            started / 1000, history.period.zone
        ).isoformat(timespec="seconds"),
        started=None if chat.started == "unknown" else chat.started,
    )


def interrupted(counted: dict[ChatKey, int] | None) -> Interruptions | None:
    if counted is None:
        return None
    return Interruptions(count=sum(counted.values()), chats=len(counted))


def per_chat(
    history: PeriodHistory, interruptions: list[InterruptedChat] | None
) -> dict[ChatKey, int] | None:
    """Interruption markers by chat of the period; None when they were not counted."""
    if interruptions is None:
        return None
    counted: dict[ChatKey, int] = {}
    for item in interruptions:
        key = (item.source_id, item.chat_id)
        if key in history.chats:
            counted[key] = counted.get(key, 0) + item.count
    return counted


def late_sessions(
    history: PeriodHistory, by_chat: dict[ChatKey, list[Prompt]]
) -> LateSessions:
    """Count each chat once per local night with a prompt in the late hours."""
    nights: set[tuple[ChatKey, object]] = set()
    repositories: Counter[str] = Counter()
    for key, prompts in by_chat.items():
        late = {
            prompt.local.date()
            for prompt in prompts
            if time(LATE_AFTER) <= prompt.local.time() < time(LATE_BEFORE)
        }
        nights.update((key, night) for night in late)
        name = repository_of(history, history.chats[key])
        if late and name is not None:
            repositories[name] += len(late)
    top = (
        min(repositories, key=lambda name: (-repositories[name], name))
        if repositories
        else None
    )
    return LateSessions(
        after_hour=LATE_AFTER,
        before_hour=LATE_BEFORE,
        sessions=len(nights),
        top_repository=top,
    )

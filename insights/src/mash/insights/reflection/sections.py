"""Checks and counts for the writeup's areas, project habits, friction and automations.

Areas tag chats like topics place them: each area is one of
``writeup_models.AREAS``, a chat has at most two, and together they tag nearly
every chat the context listed; a chat that attended to none may be left out,
up to ``untagged_allowance``. Habits are written for
exactly the context's projects, each citing only that repository's chats.
Friction carries a fix with optional memory, skill and AGENTS.md actions. An
automation rests on one of the context's repeats, numbered from 1 as the
writer saw them, cites only that repeat's messages, and takes its counts from
it.
"""

from __future__ import annotations

from collections import Counter
from collections.abc import Callable

from ..errors import AnalyticsError
from .checks import ACTIONS, count, evidence, suggested, text
from .context import MAX_CHATS, repository_of
from .history import ChatKey, PeriodHistory
from .models import ReflectionContext, RepeatedInstruction, SimilarInstruction
from .writeup_models import (
    AREAS,
    AreaWriteup,
    ProjectShare,
    ReflectionWriteup,
    RepeatSource,
)

MAX_AREAS_PER_CHAT = 2
TENDENCIES = (1, 2)
TENDENCY_TITLE = 90
TENDENCY_DETAIL = 240
FRICTIONS = (1, 3)
FRICTION_TITLE = 90
FRICTION_DETAIL = 240
FIX_TITLE = 120
FIX_DETAIL = 240
AUTOMATIONS = (0, 4)
INSTRUCTION = 160
AUTOMATION_TITLE = 90
AUTOMATION_DETAIL = 240
DRAFT = 2_000


def problems(
    writeup: ReflectionWriteup,
    history: PeriodHistory,
    facts: ReflectionContext,
    *,
    fields: frozenset[str] | None = None,
) -> list[str]:
    """Every problem with the sections, as ``field: problem`` lines."""
    found: list[str] = []
    selected = (
        fields
        if fields is not None
        else frozenset({"areas", "projects", "frictions", "automations"})
    )

    def check(step: Callable[..., None], *arguments: object) -> None:
        try:
            step(*arguments)
        except AnalyticsError as error:
            if error.code != "invalid_writeup":
                raise
            found.append(str(error))

    if "areas" in selected:
        found.extend(areas(writeup, history, facts))
    if "projects" in selected:
        found.extend(projects(writeup, history, facts, check))
    if "frictions" in selected:
        check(count, "frictions", writeup.frictions, FRICTIONS)
    for index, friction in enumerate(
        writeup.frictions if "frictions" in selected else []
    ):
        field = f"frictions[{index}]"
        check(text, f"{field}.title", friction.title, FRICTION_TITLE)
        check(text, f"{field}.detail", friction.detail, FRICTION_DETAIL)
        found.extend(evidence(f"{field}.evidence", friction.evidence, history))
        check(text, f"{field}.fix.title", friction.fix.title, FIX_TITLE)
        check(text, f"{field}.fix.detail", friction.fix.detail, FIX_DETAIL)
        check(count, f"{field}.fix.actions", friction.fix.actions, (0, ACTIONS))
        for position, action in enumerate(friction.fix.actions):
            check(suggested, f"{field}.fix.actions[{position}]", action)
    if "automations" in selected:
        found.extend(automations(writeup, history, facts, check))
    return found


def untagged_allowance(listed: int) -> int:
    """Listed chats the areas may leave out: a fifth, and at least one.

    Mashy's writer applies the same rule before saving
    (`crates/mash-dash/src/insights/reflection/areas.rs`).
    """
    return max(listed // 5, 1)


def areas(
    writeup: ReflectionWriteup, history: PeriodHistory, facts: ReflectionContext
) -> list[str]:
    found: list[str] = []
    if len(writeup.areas) > len(AREAS):
        found.append(f"areas: must hold at most {len(AREAS)} items.")
    named = Counter(area.area for area in writeup.areas)
    found.extend(
        f"areas: names {name} twice." for name, times in named.items() if times > 1
    )
    held: Counter[ChatKey] = Counter()
    for index, area in enumerate(writeup.areas):
        field = f"areas[{index}].chats"
        keys = [(ref.source_id, ref.chat_id) for ref in area.chats]
        if not 1 <= len(keys) <= MAX_CHATS:
            found.append(f"{field}: must hold 1 to {MAX_CHATS} items.")
        if len(set(keys)) != len(keys):
            found.append(f"{field}: lists a chat twice.")
        for position, key in enumerate(keys):
            if key not in history.chats:
                found.append(f"{field}[{position}]: is not a chat of this period.")
        held.update(set(keys))
    crowded = sum(times > MAX_AREAS_PER_CHAT for times in held.values())
    if crowded:
        found.append(
            f"areas: put {crowded} chats in more than {MAX_AREAS_PER_CHAT} areas;"
            f" give each chat at most {MAX_AREAS_PER_CHAT}."
        )
    listed = [(chat.ref.source_id, chat.ref.chat_id) for chat in facts.chats]
    untagged = sum(key not in held for key in listed)
    if untagged > untagged_allowance(len(listed)):
        found.append(
            f"areas: leave {untagged} of the period's {len(listed)} chats untagged;"
            " tag nearly every chat with an area."
        )
    return found


def projects(
    writeup: ReflectionWriteup,
    history: PeriodHistory,
    facts: ReflectionContext,
    check: Callable[..., None],
) -> list[str]:
    found: list[str] = []
    expected = [project.name for project in facts.projects]
    written = [project.repository for project in writeup.projects]
    if sorted(written) != sorted(expected) or len(set(written)) != len(written):
        listed = ", ".join(expected) if expected else "none"
        found.append(
            f"projects: must hold one item for each of the context's projects"
            f" ({listed})."
        )
    for index, project in enumerate(writeup.projects):
        field = f"projects[{index}].tendencies"
        check(count, field, project.tendencies, TENDENCIES)
        for position, tendency in enumerate(project.tendencies):
            item = f"{field}[{position}]"
            check(text, f"{item}.title", tendency.title, TENDENCY_TITLE)
            check(text, f"{item}.detail", tendency.detail, TENDENCY_DETAIL)
            found.extend(evidence(f"{item}.evidence", tendency.evidence, history))
            for place, quote in enumerate(tendency.evidence):
                chat = history.chats.get((quote.source_id, quote.chat_id))
                if (
                    chat is not None
                    and repository_of(history, chat) != project.repository
                ):
                    found.append(
                        f"{item}.evidence[{place}]: is not from a chat in"
                        f" {project.repository}."
                    )
    return found


def repeat_of(
    facts: ReflectionContext, source: RepeatSource
) -> RepeatedInstruction | SimilarInstruction | None:
    """The repeat an automation rests on, or None when the context has no such item."""
    items: list[RepeatedInstruction] | list[SimilarInstruction] = (
        facts.repeated_instructions
        if source.kind == "instruction"
        else facts.similar_instructions
    )
    return items[source.n - 1] if source.n <= len(items) else None


def automations(
    writeup: ReflectionWriteup,
    history: PeriodHistory,
    facts: ReflectionContext,
    check: Callable[..., None],
) -> list[str]:
    found: list[str] = []
    check(count, "automations", writeup.automations, AUTOMATIONS)
    sources = Counter(
        (item.based_on.kind, item.based_on.n) for item in writeup.automations
    )
    for index, item in enumerate(writeup.automations):
        field = f"automations[{index}]"
        if sources[(item.based_on.kind, item.based_on.n)] > 1:
            found.append(f"{field}.based_on: another automation rests on it too.")
        repeat = repeat_of(facts, item.based_on)
        messages = None if repeat is None else repeat.messages
        if repeat is None:
            listed = (
                "repeated_instructions"
                if item.based_on.kind == "instruction"
                else "similar_instructions"
            )
            found.append(f"{field}.based_on: is not the n of a {listed} item.")
        check(text, f"{field}.instruction", item.instruction, INSTRUCTION)
        found.extend(evidence(f"{field}.evidence", item.evidence, history))
        allowed = {
            (ref.source_id, ref.chat_id, ref.message_id) for ref in messages or []
        }
        for place, quote in enumerate(item.evidence):
            key = (quote.source_id, quote.chat_id, quote.message_id)
            if messages is not None and key in history.messages and key not in allowed:
                found.append(
                    f"{field}.evidence[{place}]: is not one of that repeat's messages."
                )
        draft = item.automation
        check(text, f"{field}.automation.title", draft.title, AUTOMATION_TITLE)
        check(text, f"{field}.automation.detail", draft.detail, AUTOMATION_DETAIL)
        check(text, f"{field}.automation.draft", draft.draft, DRAFT)
    return found


def with_counts(
    writeup: ReflectionWriteup, facts: ReflectionContext
) -> ReflectionWriteup:
    """Each automation's times and chats from the repeat it rests on."""
    counted = []
    for item in writeup.automations:
        repeat = repeat_of(facts, item.based_on)
        counted.append(
            item
            if repeat is None
            else item.model_copy(update={"times": repeat.times, "chats": repeat.chats})
        )
    return writeup.model_copy(update={"automations": counted})


def area_shares(
    writeup: ReflectionWriteup,
    history: PeriodHistory,
    *,
    project_names: list[str] | None = None,
) -> list[AreaWriteup]:
    """Each area's share of the period's chats, and of each habit project's chats."""
    total = len(history.chats)
    names = (
        project_names
        if project_names is not None
        else [project.repository for project in writeup.projects]
    )
    by_project: dict[str, set[ChatKey]] = {name: set() for name in names}
    for key, chat in history.chats.items():
        name = repository_of(history, chat)
        if name in by_project:
            by_project[name].add(key)
    shared: list[AreaWriteup] = []
    for area in writeup.areas:
        keys = {
            (ref.source_id, ref.chat_id) for ref in area.chats
        } & history.chats.keys()
        shared.append(
            area.model_copy(
                update={
                    "share": round(len(keys) / total, 4) if total else 0.0,
                    "projects": [
                        ProjectShare(
                            name=name,
                            share=round(len(keys & chats) / len(chats), 4)
                            if chats
                            else 0.0,
                            chats=len(keys & chats),
                        )
                        for name, chats in by_project.items()
                    ],
                }
            )
        )
    return shared

"""The period's largest repositories, each with the facts of its own habits.

A project is a repository (as ``context.repository_of`` names it) with at
least ``MIN_PROJECT_CHATS`` chats a person began (not started headless):
fewer than that is too little to call a tendency. The largest
``MAX_PROJECTS`` by the person's own prompts there are kept, with their
chats, prompts, share of the period's prompts, interruptions and
prompts judged pushback, when a decision service scored them.
"""

from __future__ import annotations

from collections.abc import Callable, Mapping

from .history import ChatKey, Prompt
from .models import Interruptions, Project, SignalCount

MAX_PROJECTS = 3
MIN_PROJECT_CHATS = 8


def projects(
    own: Mapping[ChatKey, list[Prompt]],
    person: set[ChatKey],
    repository: Callable[[ChatKey], str | None],
    interruptions: Mapping[ChatKey, int] | None,
    pushback: Mapping[ChatKey, int] | None,
    total: int,
) -> list[Project]:
    chats: dict[str, list[ChatKey]] = {}
    for key in own:
        name = repository(key)
        if name is not None:
            chats.setdefault(name, []).append(key)
    found: list[Project] = []
    for name, keys in chats.items():
        began = [key for key in keys if key in person]
        if len(began) < MIN_PROJECT_CHATS:
            continue
        prompts = sum(len(own[key]) for key in began)
        found.append(
            Project(
                name=name,
                chats=len(keys),
                person_chats=len(began),
                prompts=prompts,
                share=round(prompts / total, 4) if total else 0.0,
                interruptions=tally(keys, interruptions)
                if interruptions is not None
                else None,
                pushback=None
                if pushback is None
                else SignalCount(
                    prompts=sum(pushback.get(key, 0) for key in began),
                    chats=sum(pushback.get(key, 0) > 0 for key in began),
                ),
            )
        )
    found.sort(
        key=lambda project: (-project.prompts, -project.person_chats, project.name)
    )
    return found[:MAX_PROJECTS]


def tally(keys: list[ChatKey], counts: Mapping[ChatKey, int]) -> Interruptions:
    return Interruptions(
        count=sum(counts.get(key, 0) for key in keys),
        chats=sum(counts.get(key, 0) > 0 for key in keys),
    )

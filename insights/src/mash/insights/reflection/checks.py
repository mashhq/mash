"""The checks every part of a writeup shares: text, counts, citations, actions.

Each raises or returns ``invalid_writeup`` problems as ``field: problem``.
"""

from __future__ import annotations

import re

from ..errors import AnalyticsError
from .history import PeriodHistory
from .writeup_models import AgentsMdAction, MemoryAction, Quote, SkillAction

EVIDENCE = (1, 5)
QUOTE = 200
ACTIONS = 3
MEMORY_STATEMENT = 500
SKILL_NAME = 64
SKILL_BODY = 20_000
AGENTS_PATH = 200
AGENTS_DIFF = 20_000
SKILL = re.compile(r"[a-z0-9][a-z0-9-]*")


def invalid(field: str, problem: str) -> AnalyticsError:
    return AnalyticsError("invalid_writeup", f"{field}: {problem}")


def text(field: str, value: str, limit: int) -> None:
    if not value.strip():
        raise invalid(field, "must not be blank.")
    if len(value) > limit:
        raise invalid(field, f"must be at most {limit} characters.")


def count(field: str, items: list, bounds: tuple[int, int]) -> None:
    low, high = bounds
    if not low <= len(items) <= high:
        raise invalid(field, f"must hold {low} to {high} items.")


def suggested(field: str, action: MemoryAction | SkillAction | AgentsMdAction) -> None:
    if isinstance(action, MemoryAction):
        text(f"{field}.statement", action.statement, MEMORY_STATEMENT)
    elif isinstance(action, SkillAction):
        text(f"{field}.name", action.name, SKILL_NAME)
        if SKILL.fullmatch(action.name) is None:
            raise invalid(f"{field}.name", "must be lowercase words joined by -.")
        text(f"{field}.body", action.body, SKILL_BODY)
    elif isinstance(action, AgentsMdAction):
        agents_path(f"{field}.path", action.path)
        text(f"{field}.diff", action.diff, AGENTS_DIFF)


def agents_path(field: str, path: str) -> None:
    """A relative path to an AGENTS.md: the person's agent applies it, Mash never."""
    text(field, path, AGENTS_PATH)
    parts = path.replace("\\", "/").split("/")
    if path.startswith(("/", "\\")) or ".." in parts or parts[-1] != "AGENTS.md":
        raise invalid(field, "must be a relative path to an AGENTS.md file.")


def evidence(field: str, quotes: list[Quote], history: PeriodHistory) -> list[str]:
    """Each problem with the evidence, as ``field: problem`` lines."""
    low, high = EVIDENCE
    problems = (
        []
        if low <= len(quotes) <= high
        else [f"{field}: must hold {low} to {high} items."]
    )
    for index, quote in enumerate(quotes):
        problem = citation_problem(quote, history)
        if problem is not None:
            problems.append(f"{field}[{index}]: {problem}")
    return problems


def citation_problem(quote: Quote, history: PeriodHistory) -> str | None:
    """Why a quote does not hold in this period's history, or None when it does."""
    if not quote.quote.strip():
        return "quote must not be blank."
    if len(quote.quote) > QUOTE:
        return f"quote must be at most {QUOTE} characters."
    message = history.messages.get((quote.source_id, quote.chat_id, quote.message_id))
    if message is None:
        return "is not a message of this period."
    if quote.quote not in message.content:
        return "quote is not in that message; copy its exact words."
    return None

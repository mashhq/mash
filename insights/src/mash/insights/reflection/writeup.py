"""Check a model's writeup against the period it reflects on, then count its topics.

A writeup may only cite what the period holds: every evidence message must be
one of the period's dialogue messages and its quote words from that message's
masked text, as for memory evidence; every topic chat must be one of the
period's chats, and together the topics must hold nearly all of the chats the
context listed (`covered`). A rejection names every field that fails, one per line, so a
writer can correct them all at once.
"""

from __future__ import annotations

import re
from collections.abc import Callable

from ..errors import AnalyticsError
from .history import ChatKey, PeriodHistory
from .models import (
    AgentsMdAction,
    MemoryAction,
    Period,
    Quote,
    ReflectionWriteup,
    SkillAction,
    parse_instant,
)

HEADLINE = 90
SUMMARY = 400
TOPICS = (3, 8)
TOPIC_NAME = 40
TOPIC_DESCRIPTION = 120
TOPIC_CHATS = 200
OBSERVATIONS = (1, 3)
OBSERVATION_TITLE = 90
OBSERVATION_DETAIL = 240
EVIDENCE = (1, 5)
QUOTE = 200
SUGGESTION_TITLE = 120
SUGGESTION_DETAIL = 240
ACTIONS = 3
MEMORY_STATEMENT = 500
SKILL_NAME = 64
SKILL_BODY = 20_000
AGENTS_PATH = 200
AGENTS_DIFF = 20_000
QUESTIONS = (2, 3)
QUESTION_TEXT = 140
QUESTION_PROMPT = 600
TIME_PATTERN = 160
LABEL = 200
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


def validate(
    writeup: ReflectionWriteup,
    period: Period,
    history: PeriodHistory,
    listed: list[ChatKey],
) -> None:
    """Raise ``invalid_writeup`` naming every field that does not hold.

    ``listed`` holds the chats the context showed the writer. Each problem is
    one line, ``field: problem``, so a writer can correct all of them at once.
    """
    problems: list[str] = []

    def check(step: Callable[..., None], *arguments: object) -> None:
        try:
            step(*arguments)
        except AnalyticsError as error:
            if error.code != "invalid_writeup":
                raise
            problems.append(str(error))

    check(header, writeup, period)
    check(text, "headline", writeup.headline, HEADLINE)
    check(text, "summary", writeup.summary, SUMMARY)
    check(count, "topics", writeup.topics, TOPICS)
    for index, topic in enumerate(writeup.topics):
        field = f"topics[{index}]"
        check(text, f"{field}.name", topic.name, TOPIC_NAME)
        check(text, f"{field}.description", topic.description, TOPIC_DESCRIPTION)
        check(count, f"{field}.chats", topic.chats, (1, TOPIC_CHATS))
        keys = [(ref.source_id, ref.chat_id) for ref in topic.chats]
        if len(set(keys)) != len(keys):
            problems.append(f"{field}.chats: lists a chat twice.")
        for position, key in enumerate(keys):
            if key not in history.chats:
                problems.append(
                    f"{field}.chats[{position}]: is not a chat of this period."
                )
    check(covered, writeup, listed)
    check(count, "observations", writeup.observations, OBSERVATIONS)
    for index, observation in enumerate(writeup.observations):
        field = f"observations[{index}]"
        check(text, f"{field}.title", observation.title, OBSERVATION_TITLE)
        check(text, f"{field}.detail", observation.detail, OBSERVATION_DETAIL)
        problems.extend(evidence(f"{field}.evidence", observation.evidence, history))
    suggestion = writeup.suggestion
    check(text, "suggestion.title", suggestion.title, SUGGESTION_TITLE)
    check(text, "suggestion.detail", suggestion.detail, SUGGESTION_DETAIL)
    problems.extend(evidence("suggestion.evidence", suggestion.evidence, history))
    check(count, "suggestion.actions", suggestion.actions, (0, ACTIONS))
    for index, action in enumerate(suggestion.actions):
        check(suggested, f"suggestion.actions[{index}]", action)
    check(count, "questions", writeup.questions, QUESTIONS)
    for index, question in enumerate(writeup.questions):
        check(text, f"questions[{index}].text", question.text, QUESTION_TEXT)
        check(text, f"questions[{index}].prompt", question.prompt, QUESTION_PROMPT)
    if writeup.time_pattern is not None:
        check(text, "time_pattern", writeup.time_pattern or "", TIME_PATTERN)
    if problems:
        raise AnalyticsError("invalid_writeup", "\n".join(problems))


def uncovered_allowance(listed: int) -> int:
    """Listed chats the topics may leave out: a tenth, and at least one.

    Mashy's writer applies the same rule before saving
    (`crates/mash-dash/src/insights/reflection/topics.rs`).
    """
    return max(listed // 10, 1)


def covered(writeup: ReflectionWriteup, listed: list[ChatKey]) -> None:
    """The topics describe the whole period: they hold nearly every listed chat."""
    held = {
        (ref.source_id, ref.chat_id) for topic in writeup.topics for ref in topic.chats
    }
    missing = sum(key not in held for key in listed)
    if missing > uncovered_allowance(len(listed)):
        raise invalid(
            "topics",
            f"leave out {missing} of the period's {len(listed)} chats;"
            " put nearly every chat in a topic.",
        )


def header(writeup: ReflectionWriteup, period: Period) -> None:
    if not writeup.period.same_as(period):
        raise invalid("period", "must be the period being saved.")
    text("source_revision", writeup.source_revision, LABEL)
    text("generated_at", writeup.generated_at, LABEL)
    try:
        parse_instant(writeup.generated_at, "generated_at")
    except ValueError as error:
        raise invalid("generated_at", str(error)) from error
    for name in ("agent", "model"):
        value = getattr(writeup.generated_by, name)
        if value is not None:
            text(f"generated_by.{name}", value, LABEL)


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


def cited_chats(writeup: ReflectionWriteup) -> set[ChatKey]:
    chats = {
        (ref.source_id, ref.chat_id) for topic in writeup.topics for ref in topic.chats
    }
    chats.update((quote.source_id, quote.chat_id) for quote in quotes(writeup))
    return chats


def quotes(writeup: ReflectionWriteup) -> list[Quote]:
    found = [quote for item in writeup.observations for quote in item.evidence]
    return [*found, *writeup.suggestion.evidence]


def still_cited(writeup: ReflectionWriteup, history: PeriodHistory) -> bool:
    """Whether every chat and quote the writeup cites is still in the period."""
    return cited_chats(writeup) <= history.chats.keys() and all(
        citation_problem(quote, history) is None for quote in quotes(writeup)
    )


def with_shares(
    writeup: ReflectionWriteup, history: PeriodHistory
) -> ReflectionWriteup:
    """Mash's shares: each topic's chats as a fraction of the period's chats."""
    total = len(history.chats)
    topics = [
        topic.model_copy(
            update={
                "share": round(
                    sum(
                        (ref.source_id, ref.chat_id) in history.chats
                        for ref in topic.chats
                    )
                    / total,
                    4,
                )
                if total
                else 0.0
            }
        )
        for topic in writeup.topics
    ]
    return writeup.model_copy(update={"topics": topics})

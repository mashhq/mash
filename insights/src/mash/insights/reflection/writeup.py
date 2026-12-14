"""Check a model's writeup against the period it reflects on, then count its topics.

A writeup may only cite what the period holds: every evidence message must be
one of the period's dialogue messages and its quote words from that message's
masked text, as for memory evidence; every topic chat must be one of the
period's chats, and together the topics must hold nearly all of the chats the
context listed (`covered`); every icon must be one of the fixed list
(``icons.py``). The sections added in format 2 (areas, habits by
project, friction, automations) are checked in ``sections.py``. A rejection
names every field that fails, one per line, so a writer can correct them all
at once.
"""

from __future__ import annotations

from collections.abc import Callable

from ..errors import AnalyticsError
from . import icons, sections
from .checks import citation_problem, count, evidence, invalid, text
from .history import ChatKey, PeriodHistory
from .models import Period, ReflectionContext, parse_instant
from .writeup_models import Quote, ReflectionWriteup

HEADLINE = 90
SUMMARY = 400
TOPICS = (3, 8)
TOPIC_NAME = 40
TOPIC_DESCRIPTION = 120
TOPIC_CHATS = 200
OBSERVATIONS = (1, 3)
OBSERVATION_TITLE = 90
OBSERVATION_DETAIL = 240
QUESTIONS = (2, 3)
QUESTION_TEXT = 140
QUESTION_PROMPT = 600
TIME_PATTERN = 160
LABEL = 200


def validate(
    writeup: ReflectionWriteup,
    period: Period,
    history: PeriodHistory,
    facts: ReflectionContext,
    *,
    fields: frozenset[str] | None = None,
) -> None:
    """Raise ``invalid_writeup`` naming every field that does not hold.

    ``facts`` is the context the writer was shown. Each problem is one line,
    ``field: problem``, so a writer can correct all of them at once.
    """
    listed = [(chat.ref.source_id, chat.ref.chat_id) for chat in facts.chats]
    selected = (
        fields
        if fields is not None
        else frozenset(
            {
                "summary",
                "topics",
                "areas",
                "observations",
                "projects",
                "frictions",
                "automations",
                "questions",
                "time_pattern",
            }
        )
    )
    problems: list[str] = []

    def check(step: Callable[..., None], *arguments: object) -> None:
        try:
            step(*arguments)
        except AnalyticsError as error:
            if error.code != "invalid_writeup":
                raise
            problems.append(str(error))

    check(header, writeup, period)
    if "summary" in selected:
        check(text, "headline", writeup.headline, HEADLINE)
        check(text, "summary", writeup.summary, SUMMARY)
    if "topics" in selected:
        check(count, "topics", writeup.topics, TOPICS)
    for index, topic in enumerate(writeup.topics if "topics" in selected else []):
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
    if "topics" in selected:
        check(covered, writeup, listed)
    if "observations" in selected:
        check(count, "observations", writeup.observations, OBSERVATIONS)
    for index, observation in enumerate(
        writeup.observations if "observations" in selected else []
    ):
        field = f"observations[{index}]"
        check(text, f"{field}.title", observation.title, OBSERVATION_TITLE)
        check(text, f"{field}.detail", observation.detail, OBSERVATION_DETAIL)
        problems.extend(evidence(f"{field}.evidence", observation.evidence, history))
    problems.extend(sections.problems(writeup, history, facts, fields=selected))
    if "questions" in selected:
        check(count, "questions", writeup.questions, QUESTIONS)
    for index, question in enumerate(
        writeup.questions if "questions" in selected else []
    ):
        check(text, f"questions[{index}].text", question.text, QUESTION_TEXT)
        check(text, f"questions[{index}].prompt", question.prompt, QUESTION_PROMPT)
    if "time_pattern" in selected and writeup.time_pattern is not None:
        check(text, "time_pattern", writeup.time_pattern or "", TIME_PATTERN)
    problems.extend(icons.problems(writeup))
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


def cited_chats(writeup: ReflectionWriteup) -> set[ChatKey]:
    chats = {
        (ref.source_id, ref.chat_id)
        for group in (*writeup.topics, *writeup.areas)
        for ref in group.chats
    }
    chats.update((quote.source_id, quote.chat_id) for quote in quotes(writeup))
    return chats


def quotes(writeup: ReflectionWriteup) -> list[Quote]:
    held = [
        *writeup.observations,
        *(tendency for project in writeup.projects for tendency in project.tendencies),
        *writeup.frictions,
        *writeup.automations,
    ]
    return [quote for item in held for quote in item.evidence]


def still_cited(writeup: ReflectionWriteup, history: PeriodHistory) -> bool:
    """Whether every chat and quote the writeup cites is still in the period."""
    return cited_chats(writeup) <= history.chats.keys() and all(
        citation_problem(quote, history) is None for quote in quotes(writeup)
    )


def with_shares(
    writeup: ReflectionWriteup, history: PeriodHistory
) -> ReflectionWriteup:
    """Mash's shares: each topic's and area's chats as a fraction of the period's."""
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
    return writeup.model_copy(
        update={"topics": topics, "areas": sections.area_shares(writeup, history)}
    )

"""A bounded, deterministic sample of the period's dialogue for a model to read.

The sample shows how work unfolds, not only how chats open. Each chat offers
its own substantive prompts (not copied from another chat, not "ok" or
"continue") in turn: one from its opening, one from its middle and one from
its late turns, the start rotating from chat to chat, then the rest spread
evenly. Chats are visited round by round, one prompt each with the reply that
follows it, busiest first with repositories taking turns, so the sample spreads
across the month before it goes deep into any one chat. A cut text is the start
of the masked message, so a quote from it is still a quote of the message.
"""

from __future__ import annotations

import re
from collections.abc import Callable

from ..models import Message
from .history import ChatKey, PeriodHistory, Prompt
from .lineage import Lineage
from .models import MessageRef, SampleMessage

MAX_SAMPLE_MESSAGES = 60
MAX_SAMPLE_CHARACTERS = 600
MAX_SAMPLE_TOTAL_CHARACTERS = 30_000
# Shorter prompts say little on their own: "ok", "yes, go ahead", "continue".
MIN_SAMPLE_PROMPT_CHARACTERS = 20
MIN_SAMPLE_PROMPT_WORDS = 4
# A prompt of only these words is assent or a nudge, whatever its length.
FILLER = frozenset(
    "ok okay yes yep yeah sure please thanks thank you continue go ahead on "
    "proceed carry keep going do it that this sounds good great fine lgtm "
    "next step steps the with and then now same again".split()
)
WORD = re.compile(r"[\w']+")


def sample(
    history: PeriodHistory,
    by_chat: dict[ChatKey, list[Prompt]],
    listed: list[ChatKey],
    lineage: Lineage,
    repository: Callable[[ChatKey], str | None],
) -> list[SampleMessage]:
    replies = following_replies(history)
    queues = {
        key: picks(by_chat[key], lineage, offset)
        for offset, key in enumerate(alternate(listed, repository))
    }
    chosen: list[SampleMessage] = []
    characters = 0
    depth = 0
    while any(depth < len(queue) for queue in queues.values()):
        for key, queue in queues.items():
            if depth >= len(queue):
                continue
            prompt = queue[depth]
            pair = [prompt]
            reply = replies.get((key, prompt.ordinal))
            if reply is not None:
                pair.append(reply)
            for message in pair:
                if len(chosen) >= MAX_SAMPLE_MESSAGES:
                    return chosen
                text = message.content[:MAX_SAMPLE_CHARACTERS]
                if characters + len(text) > MAX_SAMPLE_TOTAL_CHARACTERS:
                    return chosen
                characters += len(text)
                chosen.append(sampled(message, text))
        depth += 1
    return chosen


def sampled(message: Message, text: str) -> SampleMessage:
    return SampleMessage(
        ref=MessageRef(
            source_id=message.source_id,
            chat_id=message.chat_id,
            message_id=message.id,
        ),
        role="user" if message.role == "user" else "assistant",
        text=text,
        truncated=len(text) < len(message.content),
    )


def alternate(
    listed: list[ChatKey], repository: Callable[[ChatKey], str | None]
) -> list[ChatKey]:
    """The chats in order, each repository (or none) giving one chat per round."""
    groups: dict[str | None, list[ChatKey]] = {}
    for key in listed:
        groups.setdefault(repository(key), []).append(key)
    ordered: list[ChatKey] = []
    depth = 0
    while len(ordered) < len(listed):
        ordered.extend(group[depth] for group in groups.values() if depth < len(group))
        depth += 1
    return ordered


def substantive(text: str) -> bool:
    words = WORD.findall(text.casefold())
    return (
        len(text) >= MIN_SAMPLE_PROMPT_CHARACTERS
        and len(words) >= MIN_SAMPLE_PROMPT_WORDS
        and not all(word in FILLER for word in words)
    )


def picks(prompts: list[Prompt], lineage: Lineage, offset: int) -> list[Message]:
    """A chat's own substantive prompts in the order the sample takes them.

    The opening, middle and late targets are positions among all the chat's
    prompts; each takes the nearest eligible prompt, the earlier on a tie.
    """
    ordered = sorted(prompts, key=lambda prompt: prompt.message.ordinal)
    eligible = [
        (position, prompt.message)
        for position, prompt in enumerate(ordered)
        if not lineage.is_copy(prompt.message) and substantive(prompt.text)
    ]
    if not eligible:
        return []
    last = len(ordered) - 1
    targets = [0, last // 2, last]
    rotation = offset % len(targets)
    chosen: list[int] = []
    for target in targets[rotation:] + targets[:rotation]:
        nearest = min(
            (index for index in range(len(eligible)) if index not in chosen),
            key=lambda index: (abs(eligible[index][0] - target), index),
            default=None,
        )
        if nearest is not None:
            chosen.append(nearest)
    rest = [index for index in spread(len(eligible)) if index not in chosen]
    return [eligible[index][1] for index in chosen + rest]


def spread(count: int) -> list[int]:
    """Indices 0..count-1, each next one halving the widest gap left."""
    order: list[int] = []
    intervals = [(0, count)]
    while intervals:
        following: list[tuple[int, int]] = []
        for low, high in intervals:
            if low >= high:
                continue
            middle = (low + high) // 2
            order.append(middle)
            following.extend(((low, middle), (middle + 1, high)))
        intervals = following
    return order


def following_replies(history: PeriodHistory) -> dict[tuple[ChatKey, int], Message]:
    """The first assistant message after each user message, by chat and ordinal."""
    by_chat: dict[ChatKey, list[Message]] = {}
    for (source, chat, _), message in history.messages.items():
        by_chat.setdefault((source, chat), []).append(message)
    replies: dict[tuple[ChatKey, int], Message] = {}
    for key, messages in by_chat.items():
        pending: list[int] = []
        for message in sorted(messages, key=lambda item: item.ordinal):
            if message.role == "user":
                pending.append(message.ordinal)
            elif pending:
                for ordinal in pending:
                    replies[(key, ordinal)] = message
                pending = []
    return replies

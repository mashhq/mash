"""A bounded, deterministic sample of the period's dialogue for a model to read.

Chats are visited busiest first, round by round: each round takes one more
prompt from every chat with the reply that follows it, so the sample spreads
across the month before it goes deep into any one chat. A cut text is the
start of the masked message, so a quote from it is still a quote of the message.
"""

from __future__ import annotations

from ..models import Message
from .history import ChatKey, PeriodHistory, Prompt
from .models import MessageRef, SampleMessage

MAX_SAMPLE_MESSAGES = 60
MAX_SAMPLE_CHARACTERS = 600
MAX_SAMPLE_TOTAL_CHARACTERS = 30_000


def sample(
    history: PeriodHistory,
    by_chat: dict[ChatKey, list[Prompt]],
    listed: list[ChatKey],
) -> list[SampleMessage]:
    replies = following_replies(history)
    queues = {
        key: sorted(by_chat[key], key=lambda prompt: prompt.message.ordinal)
        for key in listed
    }
    chosen: list[SampleMessage] = []
    characters = 0
    depth = 0
    while any(depth < len(queue) for queue in queues.values()):
        for key in listed:
            queue = queues[key]
            if depth >= len(queue):
                continue
            prompt = queue[depth].message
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
                chosen.append(
                    SampleMessage(
                        ref=MessageRef(
                            source_id=message.source_id,
                            chat_id=message.chat_id,
                            message_id=message.id,
                        ),
                        role="user" if message.role == "user" else "assistant",
                        text=text,
                        truncated=len(text) < len(message.content),
                    )
                )
        depth += 1
    return chosen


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

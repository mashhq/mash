"""The period's dialogue as a reflection reads it, shared by facts and citations.

The service sends a text selection: what the person typed and what agents
answered, masked, with messages an agent or program wrote on the person's side
already left out. This module keeps the period's dated dialogue from chats the
person started (subagents are excluded) and nothing else, so the context, the
citation checks and the freshness fingerprint all see the same messages.
"""

from __future__ import annotations

import hashlib
from dataclasses import dataclass, field
from datetime import datetime

import orjson

from ..analysis.runtime_notices import remove_runtime_notices
from ..dataset import validate_identity
from ..models import Chat, Dataset, Message
from .models import Period

ChatKey = tuple[str, str]
MessageKey = tuple[str, str, str]


@dataclass(frozen=True)
class Prompt:
    message: Message
    text: str
    local: datetime


@dataclass
class PeriodHistory:
    period: Period
    dataset: Dataset
    chats: dict[ChatKey, Chat] = field(default_factory=dict)
    nodes: dict[str, str] = field(default_factory=dict)
    prompts: list[Prompt] = field(default_factory=list)
    messages: dict[MessageKey, Message] = field(default_factory=dict)
    subagent_chats_excluded: int = 0
    undated_messages: int = 0

    def prompts_by_chat(self) -> dict[ChatKey, list[Prompt]]:
        grouped: dict[ChatKey, list[Prompt]] = {key: [] for key in self.chats}
        for prompt in self.prompts:
            grouped[(prompt.message.source_id, prompt.message.chat_id)].append(prompt)
        return grouped

    def fingerprint(self) -> str:
        """Hash the period's messages, so new history elsewhere leaves it unchanged.

        The service's source revision moves with any indexing on any machine,
        which would make every saved writeup stale within minutes.
        """
        digest = hashlib.sha256()
        for key, chat in sorted(self.chats.items()):
            digest.update(orjson.dumps([*key, chat.project_key, chat.project_name]))
        for key in sorted(self.messages):
            message = self.messages[key]
            digest.update(
                orjson.dumps(
                    [
                        *key,
                        message.role,
                        hashlib.sha256(message.content.encode()).hexdigest(),
                    ]
                )
            )
        return digest.hexdigest()


def read(
    dataset: Dataset, period: Period, *, exclude_subagents: bool = True
) -> PeriodHistory:
    validate_identity(dataset)
    start, end = period.bounds_ms()
    zone = period.zone
    history = PeriodHistory(period=period, dataset=dataset)
    history.nodes = {source.id: source.node for source in dataset.sources}
    chats = {(chat.source_id, chat.id): chat for chat in dataset.chats}
    subagents: set[ChatKey] = set()
    prompted: set[ChatKey] = set()
    dialogue: dict[MessageKey, Message] = {}
    for message in sorted(
        dataset.messages, key=lambda item: (item.source_id, item.chat_id, item.ordinal)
    ):
        if message.role not in {"user", "assistant"}:
            continue
        if message.origin != "person":
            continue
        created_at = message.created_at
        if created_at is None:
            history.undated_messages += 1
            continue
        if not start <= created_at < end:
            continue
        chat_key = (message.source_id, message.chat_id)
        if exclude_subagents and chats[chat_key].is_subagent:
            subagents.add(chat_key)
            continue
        text = (
            message.dialogue_text
            if message.dialogue_text is not None
            else message.content
        )
        if not text.strip():
            continue
        message = message.model_copy(update={"content": text, "dialogue_text": None})
        dialogue[(*chat_key, message.id)] = message
        if message.role == "user":
            # A bare interruption marker is the agent's record, not a prompt.
            cleaned, _ = remove_runtime_notices(text)
            if not cleaned.strip():
                continue
            local = datetime.fromtimestamp(created_at / 1000, zone)
            history.prompts.append(
                Prompt(message=message, text=cleaned.strip(), local=local)
            )
            prompted.add(chat_key)
    history.chats = {key: chats[key] for key in sorted(prompted)}
    # Citations reach only chats the person prompted in the period.
    history.messages = {
        key: value for key, value in dialogue.items() if key[:2] in prompted
    }
    history.subagent_chats_excluded = len(subagents)
    return history

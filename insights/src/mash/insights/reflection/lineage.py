"""Copied history: prompts a forked or resumed chat carries over from another.

A fork or resume copies a conversation's earlier messages into a new chat under
new message identities, keeping each message's creation time and text. Two
prompts typed separately do not share both the millisecond and the words, so a
prompt whose time and text already appear in an earlier chat is a copy, and
chats that share a copied prompt are one lineage: one line of work, however
many chats it was split into.
"""

from __future__ import annotations

from dataclasses import dataclass

from ..models import Message
from .history import ChatKey, MessageKey, Prompt


@dataclass(frozen=True)
class Lineage:
    roots: dict[ChatKey, ChatKey]
    copies: frozenset[MessageKey]

    def root(self, message: Message) -> ChatKey:
        key = (message.source_id, message.chat_id)
        return self.roots.get(key, key)

    def is_copy(self, message: Message) -> bool:
        return (message.source_id, message.chat_id, message.id) in self.copies


def lineage(prompts: list[Prompt]) -> Lineage:
    """Mark every occurrence after the first as a copy and join their chats.

    The first occurrence is the one in the chat whose first prompt is
    earliest, then the lowest chat key: a fork's copied opening shares its
    time, so which copy stands first is a fixed choice, not a claim.
    """
    started: dict[ChatKey, int] = {}
    for prompt in prompts:
        key = chat_key(prompt.message)
        created_at = prompt.message.created_at or 0
        started[key] = min(started.get(key, created_at), created_at)
    ordered = sorted(
        prompts,
        key=lambda prompt: (
            prompt.message.created_at or 0,
            started[chat_key(prompt.message)],
            chat_key(prompt.message),
            prompt.message.ordinal,
        ),
    )
    first: dict[tuple[int, str], ChatKey] = {}
    parent: dict[ChatKey, ChatKey] = {}
    copies: set[MessageKey] = set()
    for prompt in ordered:
        message = prompt.message
        key = chat_key(message)
        fingerprint = (message.created_at or 0, prompt.text)
        original = first.setdefault(fingerprint, key)
        if original == key:
            continue
        copies.add((*key, message.id))
        joined = sorted((find(parent, original), find(parent, key)))
        parent[joined[1]] = joined[0]
    return Lineage(
        roots={key: find(parent, key) for key in parent}, copies=frozenset(copies)
    )


def chat_key(message: Message) -> ChatKey:
    return (message.source_id, message.chat_id)


def find(parent: dict[ChatKey, ChatKey], key: ChatKey) -> ChatKey:
    while (above := parent.get(key, key)) != key:
        parent[key] = parent.get(above, above)
        key = above
    return key

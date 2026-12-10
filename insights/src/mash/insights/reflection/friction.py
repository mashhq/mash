"""Signs of friction in the prompts a person typed, for a writer to judge.

Two signals are structural and read the same in any language:

- ``after_interruption``: the person's first prompt after they interrupted
  the agent. The service counts interruption markers with their ordinals
  (a dialogue selection leaves the markers out), and the next own prompt in
  that chat is what the person said instead.
- ``re_ask``: a prompt that closely repeats the person's previous prompt in
  the same chat: token-set Jaccard similarity of at least ``RE_ASK`` on their
  words (``similar.words``), each with at least three.

A third, ``phrase_match``, is a heuristic fallback, English-only and tuned on
one person's phrasing: a small set of phrases a correction opens with ("no,
...", "wait, ...", "I meant", "that's wrong", "you forgot", "revert that",
"still not working"). It is never the headline count. A decision model could
replace it later (GitHub issue #256).

Only chats a person began are read (not headless), only their own prompts
(not copies), never a chat's opening prompt, which answers no agent, and
never a prompt an application composed for them (one that opens with "[",
"<" or "/": an artifact comment, a shell input, a slash command).

Measured read-only on November 2026 of one person's history and hand-checked:
after_interruption 23 of a sample of 30 (of 50) were redirections or
pushback; re_ask 3 of all 6; phrase_match 26 of a sample of 30 (of 117).
Two other signals were tried and left out: a prompt sent soon after the
previous one with no agent reply between them was a continuation, not a
re-ask, about 5 times in 6 (the agent is often still working, its tool calls
outside the dialogue); and a nudge after an agent stopped unfinished needs
the reply's stop reason, which the history does not carry.
"""

from __future__ import annotations

import re
from collections import defaultdict
from collections.abc import Iterable, Mapping

from .history import ChatKey, Prompt
from .models import (
    ChatFriction,
    FrictionCounts,
    FrictionFacts,
    FrictionPrompt,
    MessageRef,
    Signal,
    SignalCount,
)
from .similar import words

# Only a prompt's opening is read for phrases: a correction says so at once.
OPENING_CHARACTERS = 240
MAX_FRICTION_SAMPLE = 20
MAX_FRICTION_CHARACTERS = 300
RE_ASK = 0.5
MIN_RE_ASK_WORDS = 3
COMPOSED = ("[", "<", "/")
PHRASES = re.compile(
    "|".join(
        (
            r"^(?:no+|nope|nah)\b(?![ ,]+(?:need|worries|rush|problem|pressure|longer"
            r"|more|one|idea|matter|clue|doubt)\b)",
            r"^(?:wait|hold on)\b(?![ ,.!-]+(?:so|hmm|sorry)\b)",
            r"\bi meant\b",
            r"\bnot what i (?:asked|meant|wanted|said)\b",
            r"\b(?:like|as|thought) i (?:already )?said\b",
            r"\bi (?:already )?told you\b",
            r"\bthat'?s (?:wrong|not (?:right|it|what))\b",
            r"\byou'?re wrong\b",
            r"\bincorrect\b",
            r"\bwhy (?:did|didn'?t|are|would) you\b",
            r"\byou (?:stopped|didn'?t|forgot|broke|missed|ignored|removed|deleted"
            r"|skipped)\b",
            r"^(?:undo|revert|roll ?back)\b",
            r"\b(?:undo|revert|roll back) (?:that|this|it|your|those|these)\b",
            r"\bgo back to (?:what|how|the (?:old|previous|original))\b",
            r"\b(?:still|again) (?:broken|not working|doesn'?t work|failing|fails"
            r"|wrong|the same|not fixed)\b",
            r"\b(?:didn'?t|doesn'?t|does not|did not) work\b",
            r"^stop\b",
            r"^(?:don'?t|do not) (?:do|change|use|add|touch|remove|delete|make"
            r"|create|push|commit|run)\b",
        )
    )
)
# Typographic apostrophes read as plain ones.
APOSTROPHES = str.maketrans({"\u2019": "'", "\u2018": "'"})


def phrase_match(text: str) -> bool:
    opening = text.strip().casefold().translate(APOSTROPHES)[:OPENING_CHARACTERS]
    return PHRASES.search(opening) is not None


def re_asks(previous: str, current: str) -> bool:
    # A long paste repeats nothing the person retyped: compare the openings.
    before = words(previous[: OPENING_CHARACTERS * 2])
    now = words(current[: OPENING_CHARACTERS * 2])
    if len(before) < MIN_RE_ASK_WORDS or len(now) < MIN_RE_ASK_WORDS:
        return False
    return len(before & now) / len(before | now) >= RE_ASK


def signals(
    by_chat: Mapping[ChatKey, list[Prompt]],
    copies: set[tuple[str, str, str]],
    person: set[ChatKey],
    interrupted_at: Mapping[ChatKey, list[int]] | None,
) -> tuple[FrictionFacts, dict[ChatKey, ChatFriction]]:
    """The period's friction signals, and each person chat's counts.

    ``by_chat`` holds every prompt of each chat in any order, copies
    included, so a chat's opening and a prompt's predecessor are what the
    person saw; ``copies`` names the copied ones, which are never counted.
    ``interrupted_at`` gives the ordinals of each chat's interruption
    markers, or None when they were not counted.
    """
    found: dict[ChatKey, dict[int, tuple[Prompt, set[Signal]]]] = defaultdict(dict)
    read = 0
    for key in sorted(person):
        prompts = sorted(by_chat.get(key, []), key=lambda item: item.message.ordinal)
        marks = sorted((interrupted_at or {}).get(key, []))
        for position, prompt in enumerate(prompts):
            message = prompt.message
            own = (message.source_id, message.chat_id, message.id) not in copies
            if position == 0 or not own or prompt.text.lstrip().startswith(COMPOSED):
                continue
            read += 1
            previous = prompts[position - 1]
            noted: set[Signal] = set()
            if any(previous.message.ordinal < mark < message.ordinal for mark in marks):
                noted.add("after_interruption")
            if re_asks(previous.text, prompt.text):
                noted.add("re_ask")
            if phrase_match(prompt.text):
                noted.add("phrase_match")
            if noted:
                found[key][message.ordinal] = (prompt, noted)
    per_chat = {
        key: ChatFriction(
            after_interruption=None
            if interrupted_at is None
            else tally(found.get(key, {}), "after_interruption"),
            re_asks=tally(found.get(key, {}), "re_ask"),
            phrase_matches=tally(found.get(key, {}), "phrase_match"),
        )
        for key in person
    }
    return (
        FrictionFacts(
            after_interruption=None
            if interrupted_at is None
            else counted(per_chat.values(), "after_interruption"),
            re_asks=counted(per_chat.values(), "re_asks"),
            phrase_matches=counted(per_chat.values(), "phrase_matches"),
            prompts_read=read,
            sample=sampled(found),
        ),
        per_chat,
    )


def tally(found: Mapping[int, tuple[Prompt, set[Signal]]], signal: Signal) -> int:
    return sum(signal in noted for _, noted in found.values())


def counted(chats: Iterable[ChatFriction], field: str) -> SignalCount:
    values = [getattr(chat, field) or 0 for chat in chats]
    return SignalCount(prompts=sum(values), chats=sum(value > 0 for value in values))


def summed(chats: list[ChatFriction]) -> FrictionCounts:
    """A group of chats' counts; after interruptions null if any chat's is."""
    unknown = any(chat.after_interruption is None for chat in chats)
    return FrictionCounts(
        after_interruption=None if unknown else counted(chats, "after_interruption"),
        re_asks=counted(chats, "re_asks"),
        phrase_matches=counted(chats, "phrase_matches"),
    )


def sampled(
    found: Mapping[ChatKey, Mapping[int, tuple[Prompt, set[Signal]]]],
) -> list[FrictionPrompt]:
    """Structural signals first, then phrase matches, one chat at a time.

    Within each pass chats take turns, those with most first, so the sample
    spreads across the month before it goes deep into any one chat.
    """
    passes = [
        lambda noted: bool(noted - {"phrase_match"}),
        lambda noted: noted == {"phrase_match"},
    ]
    chosen: list[FrictionPrompt] = []
    for keep in passes:
        queues = sorted(
            (
                [found[key][ordinal] for ordinal in sorted(found[key])]
                for key in sorted(found)
            ),
            key=len,
            reverse=True,
        )
        queues = [[item for item in queue if keep(item[1])] for queue in queues]
        depth = 0
        while len(chosen) < MAX_FRICTION_SAMPLE and any(
            depth < len(queue) for queue in queues
        ):
            for queue in queues:
                if depth < len(queue) and len(chosen) < MAX_FRICTION_SAMPLE:
                    chosen.append(sample_prompt(*queue[depth]))
            depth += 1
    return chosen


def sample_prompt(prompt: Prompt, noted: set[Signal]) -> FrictionPrompt:
    message = prompt.message
    text = message.content[:MAX_FRICTION_CHARACTERS]
    return FrictionPrompt(
        ref=MessageRef(
            source_id=message.source_id, chat_id=message.chat_id, message_id=message.id
        ),
        signals=sorted(noted),
        text=text,
        truncated=len(text) < len(message.content),
    )

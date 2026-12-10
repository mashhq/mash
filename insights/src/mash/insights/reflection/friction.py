"""Friction: prompts in which the person pushed back on or corrected the agent.

Friction is counted only by a decision service the person configured
(``[decisions]`` in Mash's configuration; GitHub issue #256). When Mashy
writes a month, the dashboard asks this runtime for the month's candidate
prompts (``candidates``), sends each to the service with the end of the
agent's message before it, and hands the scores back (``Pushback``); the
facts then count the prompts scored at or above the threshold. Without the
service the period carries no friction counts at all: phrase rules and
structural signals (prompts after an interruption, re-asks) were tried and
read too many continuations as friction.

A candidate is a prompt a person typed in a chat they began (not headless),
their own (not a copy), never a chat's opening prompt, which answers no
agent, and never a prompt an application composed for them (one that opens
with "[", "<" or "/": an artifact comment, a shell input, a slash command).

Measured on November 2026 of one person's history against a hand-labelled
set: F1 0.69 at a threshold of 0.5.
"""

from __future__ import annotations

from collections import defaultdict
from collections.abc import Mapping
from dataclasses import dataclass

from .history import ChatKey, PeriodHistory, Prompt
from .models import FrictionFacts, FrictionPrompt, MessageRef, SignalCount
from .writeup_models import Pushback

# What the service reads of each candidate.
MAX_AGENT_SAID = 300
MAX_PERSON_WROTE = 600
MAX_FRICTION_SAMPLE = 20
# A sample spread over the month rather than one bad chat.
MAX_SAMPLE_PER_CHAT = 3
MAX_FRICTION_CHARACTERS = 300
COMPOSED = ("[", "<", "/")


@dataclass(frozen=True)
class Candidate:
    prompt: Prompt
    # The end of the agent's last message before the prompt; empty if none.
    agent_said: str

    @property
    def ref(self) -> MessageRef:
        message = self.prompt.message
        return MessageRef(
            source_id=message.source_id, chat_id=message.chat_id, message_id=message.id
        )

    @property
    def person_wrote(self) -> str:
        return self.prompt.text[:MAX_PERSON_WROTE]


def candidates(
    history: PeriodHistory,
    by_chat: Mapping[ChatKey, list[Prompt]],
    copies: set[tuple[str, str, str]],
    person: set[ChatKey],
) -> list[Candidate]:
    """The prompts a decision service judges, in chat and message order.

    ``by_chat`` holds every prompt of each chat, copies included, so a chat's
    opening prompt is what the person saw; ``copies`` names the copied ones.
    """
    replies: dict[ChatKey, list[tuple[int, str]]] = defaultdict(list)
    for (source_id, chat_id, _), message in history.messages.items():
        if message.role == "assistant":
            replies[(source_id, chat_id)].append((message.ordinal, message.content))
    found: list[Candidate] = []
    for key in sorted(person):
        prompts = sorted(by_chat.get(key, []), key=lambda item: item.message.ordinal)
        answers = sorted(replies.get(key, []))
        for position, prompt in enumerate(prompts):
            message = prompt.message
            own = (message.source_id, message.chat_id, message.id) not in copies
            if position == 0 or not own or prompt.text.lstrip().startswith(COMPOSED):
                continue
            before = [text for ordinal, text in answers if ordinal < message.ordinal]
            said = before[-1][-MAX_AGENT_SAID:] if before else ""
            found.append(Candidate(prompt=prompt, agent_said=said))
    return found


def pushback(
    found: list[Candidate], scores: Pushback
) -> tuple[FrictionFacts, dict[ChatKey, int]]:
    """The period's friction facts from the service's scores, and each chat's count.

    A candidate the scores do not name, as when history changed between
    scoring and reading, is left unscored.
    """
    by_ref = {
        (score.ref.source_id, score.ref.chat_id, score.ref.message_id): score.score
        for score in scores.scores
    }
    scored = 0
    flagged: list[tuple[float, Candidate]] = []
    per_chat: dict[ChatKey, int] = defaultdict(int)
    for candidate in found:
        message = candidate.prompt.message
        score = by_ref.get((message.source_id, message.chat_id, message.id))
        if score is None:
            continue
        scored += 1
        if score >= scores.threshold:
            flagged.append((score, candidate))
            per_chat[(message.source_id, message.chat_id)] += 1
    return (
        FrictionFacts(
            service=scores.service,
            model=scores.model,
            scorer=scores.scorer,
            threshold=scores.threshold,
            prompts_scored=scored,
            input_tokens=scores.input_tokens,
            pushback=SignalCount(prompts=len(flagged), chats=len(per_chat)),
            sample=sampled(flagged),
        ),
        dict(per_chat),
    )


def sampled(flagged: list[tuple[float, Candidate]]) -> list[FrictionPrompt]:
    """The highest-scored prompts, at most a few from any one chat."""
    ordered = sorted(
        flagged,
        key=lambda item: (
            -item[0],
            item[1].prompt.message.source_id,
            item[1].prompt.message.chat_id,
            item[1].prompt.message.ordinal,
        ),
    )
    taken: dict[ChatKey, int] = defaultdict(int)
    chosen: list[FrictionPrompt] = []
    for score, candidate in ordered:
        message = candidate.prompt.message
        key = (message.source_id, message.chat_id)
        if taken[key] >= MAX_SAMPLE_PER_CHAT:
            continue
        taken[key] += 1
        text = message.content[:MAX_FRICTION_CHARACTERS]
        chosen.append(
            FrictionPrompt(
                ref=candidate.ref,
                score=score,
                text=text,
                truncated=len(text) < len(message.content),
            )
        )
        if len(chosen) == MAX_FRICTION_SAMPLE:
            break
    return chosen

"""Instructions typed again in other words: lines that nearly match, grouped.

Each candidate line of the person's own prompts (as ``repeats.py`` picks
them, in chats a person began) is reduced to its set of words: lowercased,
with links, paths, file names and numbers dropped, and common words left
out. A line joins the earliest group whose first line shares at least
``THRESHOLD`` of their words (token-set Jaccard similarity); otherwise it
starts a group. Prefix filtering on the rarest words finds the candidates,
so a month of a few thousand lines is grouped in well under a second.

A group counts when it was typed in at least three independent lineages
(see ``lineage.py``) in at least two different wordings; one wording alone is
an exact repeat, which ``repeats.py`` reports. Lines of nothing but assent
("sounds good, let's do that") are not instructions and are left out.

Embedding the lines would group by meaning, but the reflection's runtime has
no embedding model: Insights receives vectors only from Mash's host, for an
analysis request, and a 5,554-turn clustering run on November 2026 did not
finish within 68 seconds where the facts take about one. Word overlap stays.
"""

from __future__ import annotations

import math
import re
from collections import Counter, defaultdict
from dataclasses import dataclass, field

from .history import ChatKey, Prompt
from .lineage import Lineage
from .models import MessageRef, SimilarInstruction
from .repeats import MAX_REPEAT_REFERENCES, MIN_REPEAT_CHATS, instruction_lines
from .sample import FILLER

THRESHOLD = 0.5
MIN_WORDS = 3
MAX_SIMILAR_INSTRUCTIONS = 10
URL = re.compile(r"\w+://\S+")
PATH = re.compile(r"\S*[/\\]\S*|\S+\.\w{1,5}\b")
NUMBER = re.compile(r"\d+")
WORD = re.compile(r"[a-z][a-z']+")
COMMON = frozenset(
    "the a an and or to of in on for with is it this that be we you i me my our "
    "your can could would should please just like so do does did are was were at "
    "as by from if then than also any all some what how not but have has had will "
    "there here its it's i'm let's let us".split()
)
ASSENT = FILLER | frozenset(
    "sounds good aight alright cool nice perfect awesome".split()
)


def words(line: str) -> frozenset[str]:
    text = line.casefold().replace("’", "'")
    text = NUMBER.sub(" ", PATH.sub(" ", URL.sub(" ", text)))
    return frozenset(word for word in WORD.findall(text) if word not in COMMON)


@dataclass
class Group:
    words: frozenset[str]
    lines: list[tuple[str, ChatKey, MessageRef]] = field(default_factory=list)


def similar_instructions(
    prompts: list[Prompt], lineage: Lineage
) -> list[SimilarInstruction]:
    """Groups of near-identical lines typed in three lineages or more."""
    lines: list[tuple[frozenset[str], str, ChatKey, MessageRef]] = []
    for prompt in sorted(
        prompts,
        key=lambda prompt: (
            prompt.message.created_at or 0,
            prompt.message.source_id,
            prompt.message.id,
        ),
    ):
        message = prompt.message
        if lineage.is_copy(message):
            continue
        reference = MessageRef(
            source_id=message.source_id, chat_id=message.chat_id, message_id=message.id
        )
        for line in instruction_lines(prompt.text).values():
            found = words(line)
            if len(found) >= MIN_WORDS and not found <= ASSENT:
                lines.append((found, line, lineage.root(message), reference))
    frequency = Counter(word for found, *_ in lines for word in found)

    def prefix(found: frozenset[str]) -> list[str]:
        rarest = sorted(found, key=lambda word: (frequency[word], word))
        return rarest[: len(rarest) - math.ceil(THRESHOLD * len(rarest)) + 1]

    groups: list[Group] = []
    index: dict[str, list[int]] = defaultdict(list)
    for found, line, root, reference in lines:
        best: tuple[float, int] | None = None
        for number in sorted({n for word in prefix(found) for n in index[word]}):
            leader = groups[number].words
            similarity = len(found & leader) / len(found | leader)
            if similarity >= THRESHOLD and (best is None or similarity > best[0]):
                best = (similarity, number)
        if best is None:
            groups.append(Group(words=found))
            for word in prefix(found):
                index[word].append(len(groups) - 1)
            number = len(groups) - 1
        else:
            number = best[1]
        groups[number].lines.append((line, root, reference))
    return ranked(groups)


def wording(line: str) -> str:
    return " ".join(line.casefold().split())


def ranked(groups: list[Group]) -> list[SimilarInstruction]:
    found: list[SimilarInstruction] = []
    for group in groups:
        roots: list[ChatKey] = []
        references: list[MessageRef] = []
        for _, root, reference in group.lines:
            if root not in roots:
                roots.append(root)
                references.append(reference)
        wordings = Counter(
            " ".join(line.casefold().split()) for line, *_ in group.lines
        )
        if len(roots) < MIN_REPEAT_CHATS or len(wordings) < 2:
            continue
        # The wording typed most often, the earliest on a tie.
        top = max(wordings.values())
        text = next(line for line, *_ in group.lines if wordings[wording(line)] == top)
        found.append(
            SimilarInstruction(
                text=text,
                variants=len(wordings),
                chats=len(roots),
                times=len(group.lines),
                messages=references[:MAX_REPEAT_REFERENCES],
            )
        )
    found.sort(key=lambda item: (-item.chats, -item.times, item.text))
    return found[:MAX_SIMILAR_INSTRUCTIONS]

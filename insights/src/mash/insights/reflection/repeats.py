"""Instructions the person typed again and again, found as exact repeated lines.

A line counts when the same words (ignoring case and spacing) appear in
prompts of several chats. Short replies ("yes, go ahead") and long pastes are
left out: the first are not instructions, the second are logs and code.
"""

from __future__ import annotations

import re
from collections import defaultdict

from .history import Prompt
from .models import MessageRef, RepeatedInstruction

MAX_REPEATED_INSTRUCTIONS = 10
MAX_REPEAT_REFERENCES = 8
# Fewer chats than this is coincidence, not a habit.
MIN_REPEAT_CHATS = 3
MIN_INSTRUCTION_CHARACTERS = 20
MAX_INSTRUCTION_CHARACTERS = 280
SPACE = re.compile(r"\s+")
# Quoted text, code fences and list markers are not the person's own instruction.
SKIPPED = re.compile(r"^(```|~~~|>|\$ )")


def instruction_lines(text: str) -> dict[str, str]:
    """Normalized key to the line as typed, for each candidate line of a prompt."""
    lines: dict[str, str] = {}
    for raw in text.splitlines():
        line = raw.strip()
        if not MIN_INSTRUCTION_CHARACTERS <= len(line) <= MAX_INSTRUCTION_CHARACTERS:
            continue
        if SKIPPED.match(line) or len(line.split()) < 3:
            continue
        lines.setdefault(SPACE.sub(" ", line).casefold(), line)
    return lines


def repeated_instructions(prompts: list[Prompt]) -> list[RepeatedInstruction]:
    chats: dict[str, set[tuple[str, str]]] = defaultdict(set)
    messages: dict[str, list[MessageRef]] = defaultdict(list)
    shown: dict[str, str] = {}
    ordered = sorted(
        prompts,
        key=lambda prompt: (
            prompt.message.created_at or 0,
            prompt.message.source_id,
            prompt.message.id,
        ),
    )
    for prompt in ordered:
        message = prompt.message
        for key, line in instruction_lines(prompt.text).items():
            shown.setdefault(key, line)
            chats[key].add((message.source_id, message.chat_id))
            messages[key].append(
                MessageRef(
                    source_id=message.source_id,
                    chat_id=message.chat_id,
                    message_id=message.id,
                )
            )
    repeated = sorted(
        (key for key in chats if len(chats[key]) >= MIN_REPEAT_CHATS),
        key=lambda key: (-len(chats[key]), -len(messages[key]), key),
    )
    return [
        RepeatedInstruction(
            text=shown[key],
            chats=len(chats[key]),
            messages=messages[key][:MAX_REPEAT_REFERENCES],
        )
        for key in repeated[:MAX_REPEATED_INSTRUCTIONS]
    ]

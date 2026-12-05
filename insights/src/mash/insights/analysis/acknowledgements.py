"""Conservative standalone acknowledgement handling within a selected scope."""

import re

from ..models import Message
from .cleaning import Identity
from .models import PreparationChanges, UnitRef

WORDS = re.compile(r"\w+", re.UNICODE)
ACKNOWLEDGEMENTS = frozenset({"yes", "yeah", "yep", "yup", "okay", "ok", "thanks"})
CONTEXT_CHARACTERS = 4000


def is_acknowledgement(content: str) -> bool:
    """Recognize a bounded English allowlist, including repeated 'ok' tokens."""
    if re.fullmatch(r"[\w\s.!?,…]+", content) is None:
        return False
    words = WORDS.findall(content.casefold())
    if words == ["thank", "you"]:
        return True
    return bool(words) and all(
        word in ACKNOWLEDGEMENTS or re.fullmatch(r"(?:ok){2,}", word) for word in words
    )


def exclude(
    messages: dict[Identity, list[Message]],
) -> tuple[dict[Identity, list[Message]], int]:
    kept = {
        key: [message for message in items if not is_acknowledgement(message.content)]
        for key, items in messages.items()
    }
    removed = sum(len(items) - len(kept[key]) for key, items in messages.items())
    return kept, removed


def contextualize(
    contents: dict[Identity, str],
    messages: dict[Identity, list[Message]],
    changes: PreparationChanges,
) -> tuple[dict[Identity, str], dict[Identity, list[UnitRef]]]:
    """Borrow one preceding selected substantive turn, without recursive context."""
    result = contents.copy()
    references: dict[Identity, list[UnitRef]] = {}
    preceding: dict[tuple[str, str], Identity] = {}
    ordered = sorted(
        messages,
        key=lambda key: (
            key[:2],
            min(m.ordinal for m in messages[key]),
            key[2] or "",
        ),
    )
    for key in ordered:
        original = "\n".join(message.content for message in messages[key])
        if not is_acknowledgement(original):
            if contents[key].strip():
                preceding[key[:2]] = key
            continue
        previous = preceding.get(key[:2])
        if previous is None:
            changes.context_unavailable_units += 1
            continue
        result[key] = contents[previous][-CONTEXT_CHARACTERS:] + "\n\n" + contents[key]
        references[key] = [
            UnitRef(source_id=previous[0], chat_id=previous[1], turn_id=previous[2])
        ]
        changes.contextualized_units += 1
    return result, references

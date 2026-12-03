"""Reproducible analysis-only cleanup, with independently filtered display terms."""

import re
from collections import defaultdict

from .controls import AnalysisControls
from .models import PreparationChanges

Identity = tuple[str, str, str | None]
PARAGRAPHS = re.compile(r"\n\s*\n")
PATHS = re.compile(
    r"(?<![\w:/])(?:[A-Za-z]:[\\/]|\.{1,2}/|~/|/)[^\s<>\"'`]+"
    r"|(?<![\w:/])(?:[\w.-]+/)+[\w.-]+\.[A-Za-z0-9]+"
)
WORDS = re.compile(r"(?u)\b\w\w+\b")


def phrase_pattern(terms: list[str]) -> re.Pattern[str] | None:
    if not terms:
        return None
    phrases = "|".join(
        re.escape(term) for term in sorted(set(terms), key=len, reverse=True)
    )
    return re.compile(r"(?<!\w)(?:" + phrases + r")(?!\w)", re.IGNORECASE)


def clean(
    contents: dict[Identity, str], controls: AnalysisControls
) -> tuple[dict[Identity, str], PreparationChanges]:
    changes = PreparationChanges()
    repeated: set[str] = set()
    if controls.exclude_repeated_paragraphs:
        occurrences: dict[str, set[tuple[str, str]]] = defaultdict(set)
        for key, content in contents.items():
            for paragraph in PARAGRAPHS.split(content):
                normalized = " ".join(paragraph.split())
                if len(normalized) >= 80:
                    occurrences[normalized].add(key[:2])
        repeated = {text for text, chats in occurrences.items() if len(chats) >= 3}
    phrases = phrase_pattern(controls.exclude_terms)
    cleaned = {}
    for key, original in contents.items():
        content = original
        if repeated:
            kept = []
            for paragraph in PARAGRAPHS.split(content):
                if " ".join(paragraph.split()) in repeated:
                    changes.repeated_paragraphs += 1
                else:
                    kept.append(paragraph)
            content = "\n\n".join(kept)
        if controls.exclude_paths:
            content, removed = PATHS.subn(" ", content)
            changes.removed_paths += removed
        if phrases is not None:
            content, removed = phrases.subn(" ", content)
            changes.removed_terms += removed
        changes.affected_units += int(content != original)
        cleaned[key] = content
    return cleaned, changes


def display_mask(
    words: list[str], contents: list[str], controls: AnalysisControls
) -> list[bool]:
    phrases = phrase_pattern(controls.label_exclude_terms)
    path_words: set[str] = set()
    if controls.label_exclude_paths:
        for content in contents:
            for path in PATHS.finditer(content):
                path_words.update(
                    word.casefold() for word in WORDS.findall(path.group())
                )
    return [
        (phrases is None or phrases.search(word) is None)
        and not any(token.casefold() in path_words for token in word.split())
        for word in words
    ]

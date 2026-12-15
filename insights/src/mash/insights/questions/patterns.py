"""Group similar phrases, and find the steps that recur in order across chats.

Phrases are compared by their words (TF-IDF over words and word pairs) and
joined by average-linkage clustering under a fixed cosine distance, so the
same phrases always give the same groups. A sequence labels each phrase by
its group, reads each chat's labels in order, and counts the ordered
subsequences of up to three steps that several chats share; with anchor
words it reads only what comes before the first phrase that holds one.
"""

from collections import defaultdict
from itertools import combinations

import numpy as np
from sklearn.cluster import AgglomerativeClustering
from sklearn.feature_extraction.text import TfidfVectorizer

from .models import (
    PatternGroup,
    PatternItem,
    PatternSequence,
    PatternsRequest,
    PatternsResult,
)

# Cosine distance under which two phrases' groups are joined.
DISTANCE = 0.85
MAX_GROUPS = 12
MAX_PATTERNS = 10
MAX_LENGTH = 3
# Labels of one chat read for a sequence; more are cut from its start.
MAX_STEPS_PER_CHAT = 24
LABEL_TERMS = 3


def execute(request: PatternsRequest) -> PatternsResult:
    labels, groups = group(request.items)
    if request.kind == "group":
        return PatternsResult(groups=groups, patterns=[])
    patterns, anchored = sequences(request.items, labels, request.anchor)
    return PatternsResult(groups=groups, patterns=patterns, anchored_chats=anchored)


def group(items: list[PatternItem]) -> tuple[list[str], list[PatternGroup]]:
    """Each item's group label, and the groups that span two chats or more."""
    if not items:
        return [], []
    texts = [item.text.lower() for item in items]
    try:
        vectorizer = TfidfVectorizer(
            ngram_range=(1, 2), stop_words="english", sublinear_tf=True
        )
        matrix = vectorizer.fit_transform(texts)
    except ValueError:
        # Nothing but stop words: every phrase is its own.
        return [item.text for item in items], []
    terms = vectorizer.get_feature_names_out()
    dense = matrix.toarray()
    if len(items) == 1:
        assignment = np.zeros(1, dtype=int)
    else:
        empty = ~dense.any(axis=1)
        # Rows with no terms cannot be compared by cosine; give each a term of
        # its own so they stay apart.
        if empty.any():
            extra = np.zeros((len(items), int(empty.sum())))
            extra[np.flatnonzero(empty), np.arange(int(empty.sum()))] = 1.0
            dense = np.hstack([dense, extra])
        assignment = AgglomerativeClustering(
            n_clusters=None,
            metric="cosine",
            linkage="average",
            distance_threshold=DISTANCE,
        ).fit_predict(dense)
    members: dict[int, list[int]] = defaultdict(list)
    for index, cluster in enumerate(assignment):
        members[int(cluster)].append(index)
    labels = [""] * len(items)
    found: list[tuple[int, int, PatternGroup]] = []
    for cluster, indexes in members.items():
        rows = dense[indexes, : len(terms)]
        centre = rows.mean(axis=0)
        top = [terms[i] for i in np.argsort(-centre)[:LABEL_TERMS] if centre[i] > 0]
        label = ", ".join(top) or items[indexes[0]].text[:60]
        for index in indexes:
            labels[index] = label
        chats = {items[index].chat for index in indexes}
        if len(chats) < 2:
            continue
        closeness = rows @ centre
        ordered = [indexes[i] for i in np.argsort(-closeness, kind="stable")]
        found.append(
            (
                -len(chats),
                cluster,
                PatternGroup(
                    label=label,
                    items=[items[index].handle for index in ordered],
                    chats=len(chats),
                ),
            )
        )
    found.sort(key=lambda entry: (entry[0], entry[2].label))
    return labels, [entry[2] for entry in found[:MAX_GROUPS]]


def sequences(
    items: list[PatternItem], labels: list[str], anchor: list[str]
) -> tuple[list[PatternSequence], int]:
    """Ordered steps several chats share, and how many chats held the anchor."""
    words = [word.lower() for word in anchor]
    by_chat: dict[str, list[tuple[str, str]]] = defaultdict(list)
    anchored: set[str] = set()
    for item, label in zip(items, labels, strict=True):
        if item.chat in anchored:
            continue
        if words and any(word in item.text.lower() for word in words):
            anchored.add(item.chat)
            continue
        steps = by_chat[item.chat]
        if not steps or steps[-1][0] != label:
            steps.append((label, item.handle))
    chats = [chat for chat in by_chat if not words or chat in anchored]
    support: dict[tuple[str, ...], set[str]] = defaultdict(set)
    example: dict[tuple[str, ...], list[str]] = {}
    for chat in chats:
        steps = by_chat[chat][-MAX_STEPS_PER_CHAT:]
        for length in range(1, MAX_LENGTH + 1):
            for chosen in combinations(range(len(steps)), length):
                key = tuple(steps[i][0] for i in chosen)
                if len(set(key)) < length:
                    continue
                if chat not in support[key]:
                    support[key].add(chat)
                    example.setdefault(key, [steps[i][1] for i in chosen])
    needed = max(2, (len(chats) + 4) // 5)
    frequent = [key for key, held in support.items() if len(held) >= needed]
    # Longer shared orders first, then the commoner; drop one contained in a
    # longer one that as many chats share.
    frequent.sort(key=lambda key: (-len(key), -len(support[key]), key))
    kept: list[tuple[str, ...]] = []
    for key in frequent:
        if any(
            len(support[longer]) >= len(support[key]) and contains(longer, key)
            for longer in kept
        ):
            continue
        kept.append(key)
    patterns = [
        PatternSequence(steps=list(key), example=example[key], chats=len(support[key]))
        for key in kept[:MAX_PATTERNS]
    ]
    return patterns, len(anchored)


def contains(longer: tuple[str, ...], shorter: tuple[str, ...]) -> bool:
    """Whether ``shorter`` is an ordered subsequence of ``longer``."""
    position = iter(longer)
    return all(step in position for step in shorter)

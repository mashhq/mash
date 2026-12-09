"""Shared reproducibility metadata and bounded lexical features."""

import hashlib
from datetime import UTC, datetime
from uuid import uuid4

import numpy as np
import sklearn
from numpy.typing import NDArray
from sklearn.feature_extraction.text import (
    ENGLISH_STOP_WORDS,
    CountVectorizer,
    TfidfVectorizer,
)

from ..errors import AnalyticsError
from .cleaning import display_mask
from .controls import AnalysisControls
from .models import AnalysisOptions, AnalysisProvenance, PreparedAnalysis, TopicTerm


def ranked_terms(
    scores: NDArray[np.float64],
    words: NDArray[np.str_],
    contents: list[str],
    controls: AnalysisControls,
    *,
    limit: int,
) -> list[int]:
    """Select lexical MMR terms, retaining stable weight order to break ties.

    Relevance is the original weight divided by the largest eligible weight.
    Redundancy is maximum token-set Jaccard similarity to a selected term.
    The first term always has the largest eligible weight. Later terms maximize
    (1 - diversity) * relevance - diversity * redundancy. This changes only
    displayed selection and order, never fitted weights or assignments.
    """
    allowed = display_mask(list(words), contents, controls)
    order = [
        int(index)
        for index in np.argsort(-scores, kind="stable")
        if scores[index] > 0 and allowed[index]
    ]
    diversity = controls.keyword_diversity
    if not diversity or len(order) < 2:
        return order[:limit]
    tokens = [set(str(words[index]).casefold().split()) for index in order]
    relevance = scores[order] / scores[order[0]]
    redundancy = np.zeros(len(order))
    used = np.zeros(len(order), dtype=bool)
    selected = []
    candidate = 0
    for _ in range(min(limit, len(order))):
        selected.append(order[candidate])
        overlap = np.array(
            [
                len(term & tokens[candidate]) / len(term | tokens[candidate])
                for term in tokens
            ]
        )
        redundancy = np.maximum(redundancy, overlap)
        used[candidate] = True
        ranking = (1 - diversity) * relevance - diversity * redundancy
        ranking[used] = -np.inf
        candidate = int(np.argmax(ranking))
    return selected


def terms(components, words, contents: list[str], options: AnalysisOptions):
    order = ranked_terms(components, words, contents, options.controls, limit=25)
    total = components.sum()
    measured = (
        [
            TopicTerm(term=str(words[index]), weight=float(components[index] / total))
            for index in order[:25]
        ]
        if total > 0
        else []
    )
    return [str(words[index]) for index in order[:6]], measured


def distinctive_labels(
    components: NDArray[np.float64],
    words: NDArray[np.str_],
    contents: list[str],
    options: AnalysisOptions,
) -> list[str]:
    """Name each topic by terms it uses more than the other topics do.

    A term scores its share of the topic times the topic's share of that term
    across all topics (weight × exclusivity), so a word every topic shares
    cannot name one of them. Stored keywords and term weights stay in model
    weight order; only the label changes.
    """
    totals = components.sum(axis=1, keepdims=True)
    shares = np.divide(
        components, totals, out=np.zeros_like(components), where=totals > 0
    )
    spread = shares.sum(axis=0)
    exclusivity = np.divide(shares, spread, out=np.zeros_like(shares), where=spread > 0)
    labels = []
    for index, row in enumerate(shares * exclusivity):
        order = ranked_terms(row, words, contents, options.controls, limit=3)
        labels.append(
            " · ".join(str(words[term]) for term in order) or f"Theme {index + 1}"
        )
    return labels


BROAD_SHARE = 2.5


def broad_topics(mixtures: NDArray[np.float64]) -> NDArray[np.bool_]:
    """Flag themes holding over 2.5 times an even share of all topic weight.

    Such a theme usually gathers the general conversation a selection shares
    rather than one subject, whatever words name it: with eight themes, one
    holding over 31% of the weight. With two themes none can qualify.
    """
    total = mixtures.sum()
    if total <= 0:
        return np.zeros(mixtures.shape[1], dtype=bool)
    return mixtures.sum(axis=0) / total > BROAD_SHARE / mixtures.shape[1]


def provenance(
    prepared: PreparedAnalysis, options: AnalysisOptions, algorithm: str
) -> AnalysisProvenance:
    return AnalysisProvenance(
        operation="topics" if options.action == "topics" else "clusters",
        source_revision=prepared.source_revision,
        sources=prepared.sources,
        scope=prepared.scope,
        excluded_undated_messages=prepared.excluded_undated_messages,
        excluded_automated_messages=prepared.excluded_automated_messages,
        executed_at=datetime.now(UTC).isoformat(),
        run_id=uuid4().hex,
        request=options,
        input_fingerprint=hashlib.sha256(
            "\n".join(unit.fingerprint for unit in prepared.units).encode()
        ).hexdigest(),
        algorithm=algorithm,
        software={"scikit-learn": sklearn.__version__, "numpy": np.__version__},
    )


# Conversational English that carries tone or turn-taking rather than subject
# matter. scikit-learn's list covers function words only, so without these the
# largest theme in real agent history was labelled "like · think · just".
# Changing this list changes results: bump STOP_WORDS_VERSION with it.
CONVERSATIONAL_FILLER = frozenset(
    {
        "actually", "alright", "anyway", "awesome", "basically", "btw", "cool",
        "did", "does", "doing", "don", "dont", "fine", "going", "gonna", "good",
        "got", "great", "guess", "hey", "hi", "hmm", "ig", "im", "just",
        "kinda", "know", "let", "lets", "like", "ll", "look", "looks", "lot",
        "make", "maybe", "mean", "need", "nice", "oh", "ok", "okay", "perfect",
        "please", "pls", "probably", "really", "said", "say", "sorry", "sounds",
        "stuff", "sure", "tbh", "thank", "thanks", "thing", "things", "think",
        "thx", "use", "using", "ve", "wait", "wanna", "want", "way", "ya",
        "yea", "yeah", "yep", "yes", "yup",
    }
)  # fmt: skip
STOP_WORDS_VERSION = "english-conversational-v1"
STOP_WORDS = sorted(ENGLISH_STOP_WORDS | CONVERSATIONAL_FILLER)
MAX_DOCUMENT_SHARE = 0.5
MIN_DOCUMENTS = 2


def document_limits(count: int) -> tuple[int, float]:
    """Prune rare and near-ubiquitous terms only where a selection can afford it.

    A term in more than half of ten or more documents describes the selection,
    not a theme within it. With twenty or more documents a term must appear in
    two of them, so one long chat cannot name a theme alone.
    """
    return (
        MIN_DOCUMENTS if count >= 20 else 1,
        MAX_DOCUMENT_SHARE if count >= 10 else 1.0,
    )


def vocabulary_recipe(*, counts: bool, limits: tuple[int, float] | None) -> str:
    """Describe the features exactly, so provenance distinguishes earlier runs."""
    recipe = (
        f"{'count' if counts else 'tfidf'}-unicode-1-2gram-20000-"
        f"{STOP_WORDS_VERSION}-stopwords"
    )
    if limits is not None:
        recipe += f"-mindf{limits[0]}-maxdf{limits[1]:g}"
    return recipe


def vocabulary(
    contents: list[str], *, counts: bool = False, limits: tuple[int, float] = (1, 1.0)
):
    min_df, max_df = limits
    vectorizer = (
        CountVectorizer(
            max_features=20_000,
            ngram_range=(1, 2),
            strip_accents="unicode",
            stop_words=STOP_WORDS,
            min_df=min_df,
            max_df=max_df,
        )
        if counts
        else TfidfVectorizer(
            max_features=20_000,
            ngram_range=(1, 2),
            sublinear_tf=True,
            strip_accents="unicode",
            stop_words=STOP_WORDS,
            min_df=min_df,
            max_df=max_df,
        )
    )
    try:
        matrix = vectorizer.fit_transform(contents)
    except ValueError as error:
        raise AnalyticsError(
            "no_vocabulary", "The selection has no usable words; include more dialogue."
        ) from error
    return matrix, vectorizer.get_feature_names_out()

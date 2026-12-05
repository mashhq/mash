"""Shared reproducibility metadata and bounded lexical features."""

import hashlib
from datetime import UTC, datetime
from uuid import uuid4

import numpy as np
import sklearn
from numpy.typing import NDArray
from sklearn.feature_extraction.text import CountVectorizer, TfidfVectorizer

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


def provenance(
    prepared: PreparedAnalysis, options: AnalysisOptions, algorithm: str
) -> AnalysisProvenance:
    return AnalysisProvenance(
        operation="topics" if options.action == "topics" else "clusters",
        source_revision=prepared.source_revision,
        sources=prepared.sources,
        scope=prepared.scope,
        excluded_undated_messages=prepared.excluded_undated_messages,
        executed_at=datetime.now(UTC).isoformat(),
        run_id=uuid4().hex,
        request=options,
        input_fingerprint=hashlib.sha256(
            "\n".join(unit.fingerprint for unit in prepared.units).encode()
        ).hexdigest(),
        algorithm=algorithm,
        software={"scikit-learn": sklearn.__version__, "numpy": np.__version__},
    )


def vocabulary(contents: list[str], *, counts: bool = False):
    vectorizer = (
        CountVectorizer(
            max_features=20_000,
            ngram_range=(1, 2),
            strip_accents="unicode",
            stop_words="english",
        )
        if counts
        else TfidfVectorizer(
            max_features=20_000,
            ngram_range=(1, 2),
            sublinear_tf=True,
            strip_accents="unicode",
            stop_words="english",
        )
    )
    try:
        matrix = vectorizer.fit_transform(contents)
    except ValueError as error:
        raise AnalyticsError(
            "no_vocabulary", "The selection has no usable words; include more dialogue."
        ) from error
    return matrix, vectorizer.get_feature_names_out()

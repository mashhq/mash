"""Shared reproducibility metadata and bounded lexical features."""

import hashlib
from datetime import UTC, datetime
from uuid import uuid4

import numpy as np
import sklearn
from sklearn.feature_extraction.text import CountVectorizer, TfidfVectorizer

from ..errors import AnalyticsError
from .cleaning import display_mask
from .models import AnalysisOptions, AnalysisProvenance, PreparedAnalysis, TopicTerm


def terms(components, words, contents: list[str], options: AnalysisOptions):
    allowed = display_mask(list(words), contents, options.controls)
    order = [
        index
        for index in np.argsort(-components, kind="stable")
        if components[index] > 0 and allowed[index]
    ]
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
        snapshot_id=prepared.snapshot_id,
        sources=prepared.sources,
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

"""BERTopic over canonical local embeddings, retaining Mash source identities."""

from __future__ import annotations

from importlib.metadata import version
from typing import cast

import numpy as np
from numpy.typing import NDArray
from scipy.sparse import csr_matrix
from sklearn.cluster import HDBSCAN, KMeans
from sklearn.feature_extraction.text import CountVectorizer

from ..errors import AnalyticsError
from .fit_common import terms
from .models import AnalysisOptions, PreparedAnalysis, PreparedUnit, Topic
from .qualification import qualify, signature


def discover(
    prepared: PreparedAnalysis,
    options: AnalysisOptions,
    vectors: NDArray[np.float64],
) -> tuple[list[PreparedUnit], NDArray[np.float64], list[Topic], str, list[str]]:
    try:
        from bertopic import BERTopic
        from bertopic.dimensionality import BaseDimensionalityReduction
        from umap import UMAP
    except ImportError as error:
        raise AnalyticsError(
            "bertopic_unavailable",
            "BERTopic requires the optional mash-insights[bertopic] package. "
            "Install it in the Python environment running Mash Insights.",
        ) from error

    units = prepared.units
    automatic = options.topic_count == "auto"
    distinct = len(np.unique(vectors, axis=0))
    minimum = options.controls.min_cluster_size or 5
    samples = options.controls.min_samples or 3
    if automatic and len(units) < max(5, minimum, samples):
        raise AnalyticsError(
            "insufficient_units",
            f"Automatic BERTopic needs at least {max(5, minimum, samples)} usable "
            "chats or turns with these density settings. Include more dialogue "
            "or choose a fixed topic count.",
        )
    if automatic and distinct < 2:
        raise AnalyticsError(
            "insufficient_variation",
            "Automatic BERTopic needs varied dialogue embeddings. "
            "Include more varied chats or choose a fixed topic count of one.",
        )
    if options.topic_count != "auto" and options.topic_count > distinct:
        raise AnalyticsError(
            "topic_count",
            "Choose no more topics than distinct dialogue embeddings "
            "in this selection.",
        )
    contents = [unit.content for unit in units]
    vectorizer = CountVectorizer(
        max_features=20_000,
        ngram_range=(1, 2),
        strip_accents="unicode",
        stop_words="english",
    )
    try:
        vocabulary = vectorizer.fit_transform(contents)
    except ValueError as error:
        raise AnalyticsError(
            "no_vocabulary", "The selection has no usable words; include more dialogue."
        ) from error
    # BERTopic 0.17's c-TF-IDF squeezes a one-feature vocabulary into a scalar.
    # Reject that unsupported input before its sparse diagonal construction fails.
    if vocabulary.shape[1] < 2:
        raise AnalyticsError(
            "no_vocabulary",
            "BERTopic needs at least two usable terms in the selection.",
        )
    reduction = (
        UMAP(
            n_components=5,
            n_neighbors=min(15, len(units) - 1),
            min_dist=0.0,
            metric="cosine",
            random_state=options.seed,
            n_jobs=1,
            init="random",
            compatibility_layout=True,
        )
        if automatic
        else BaseDimensionalityReduction()
    )
    clustering = (
        HDBSCAN(min_cluster_size=minimum, min_samples=samples, n_jobs=1, copy=True)
        if automatic
        else KMeans(
            n_clusters=options.topic_count, random_state=options.seed, n_init=10
        )
    )
    # Passing embeddings skips BERTopic's embedding backend selection. Keeping its
    # representation model unset also prevents model-assisted labels or downloads.
    model = BERTopic(
        language="multilingual",
        embedding_model=None,
        umap_model=reduction,
        hdbscan_model=clustering,
        vectorizer_model=vectorizer,
        nr_topics=None,
        top_n_words=25,
        calculate_probabilities=False,
        verbose=False,
    )
    try:
        assigned, _ = model.fit_transform(contents, embeddings=vectors)
    except (ValueError, TypeError) as error:
        raise AnalyticsError(
            "bertopic_fit",
            "BERTopic could not fit this selection. Include more varied dialogue "
            "or choose a different topic count.",
        ) from error
    labels = np.asarray(assigned)
    all_groups = sorted(set(assigned))
    groups = [group for group in all_groups if group >= 0]
    if len(groups) > 50:
        raise AnalyticsError(
            "topic_count",
            "Automatic BERTopic found more than 50 topics. Narrow the selection "
            "or increase the minimum group size.",
        )
    weights = np.array([labels == group for group in groups], dtype=np.float64).T
    if not groups:
        weights = np.empty((len(units), 0))
    recipe = (
        f"umap-5-cosine-neighbors{min(15, len(units) - 1)}-random;"
        f"hdbscan-euclidean-minimum{minimum}-samples{samples}"
        if automatic
        else "full-embeddings;kmeans-ninit10"
    )
    algorithm = (
        f"bertopic-{version('bertopic')};{recipe};"
        "ctfidf-unicode-1-2gram-20000-english-stopwords;exclusive-assignment"
    )
    words = model.vectorizer_model.get_feature_names_out()
    summaries = []
    for column, group in enumerate(groups):
        # BERTopic builds its public c_tf_idf_ matrix in sorted topic-ID order,
        # including the -1 outlier row. Use returned IDs after its frequency remap.
        components = (
            cast(csr_matrix, model.c_tf_idf_)[all_groups.index(group)].toarray().ravel()
        )
        keywords, measured = terms(components, words, contents, options)
        membership = weights[:, column]
        support = qualify(units, membership, options)
        selected = np.flatnonzero(membership)
        center = vectors[selected].mean(axis=0)
        ranked = sorted(selected, key=lambda row: -float(vectors[row] @ center))
        summaries.append(
            Topic(
                id=f"topic-{column + 1}",
                label=" · ".join(keywords[:3]) or f"Theme {column + 1}",
                keywords=keywords,
                terms=measured,
                weighted_units=None,
                matched_units=len(selected),
                representative_units=[units[row].ref for row in ranked[:3]],
                qualification=support,
                signature=signature(algorithm, units, membership),
            )
        )
    return (
        units,
        weights,
        summaries,
        algorithm,
        [
            "BERTopic assigns each chat or turn to at most one theme. "
            "Assignments are binary membership indicators.",
            "Automatic grouping may leave dialogue unassigned. Fixed topic counts "
            "partition every usable unit in the original embedding space.",
            "Theme words use class-based TF-IDF. Supporting examples are selected "
            "by proximity to the group's mean canonical embedding.",
        ],
    )

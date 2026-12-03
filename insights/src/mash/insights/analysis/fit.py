"""Deterministic local models. The caller runs this module in a killable worker."""

import hashlib
import warnings
from datetime import UTC, datetime
from uuid import uuid4

import numpy as np
import sklearn
from sklearn.cluster import HDBSCAN, KMeans
from sklearn.decomposition import NMF, PCA
from sklearn.exceptions import ConvergenceWarning
from sklearn.feature_extraction.text import TfidfVectorizer

from ..errors import AnalyticsError
from .models import (
    AnalysisOptions,
    AnalysisProvenance,
    Cluster,
    EmbeddingBatch,
    Member,
    PreparedAnalysis,
    Topic,
    TopicTerm,
)
from .results import ClusterResult, TopicResult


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


def vocabulary(contents: list[str]):
    vectorizer = TfidfVectorizer(
        max_features=20_000,
        ngram_range=(1, 2),
        sublinear_tf=True,
        strip_accents="unicode",
        stop_words="english",
    )
    try:
        matrix = vectorizer.fit_transform(contents)
    except ValueError as error:
        raise AnalyticsError(
            "no_vocabulary", "The selection has no usable words; include more dialogue."
        ) from error
    return matrix, vectorizer.get_feature_names_out()


def topics(prepared: PreparedAnalysis, options: AnalysisOptions) -> TopicResult:
    if not prepared.units:
        raise AnalyticsError(
            "empty_analysis", "The selection contains no usable dialogue."
        )
    matrix, words = vocabulary([unit.content for unit in prepared.units])
    usable = np.asarray(matrix.getnnz(axis=1)).ravel() > 0
    matrix = matrix[usable]
    units = [unit for unit, keep in zip(prepared.units, usable, strict=True) if keep]
    maximum = min(len(units), len(words), 50)
    if options.topic_count > maximum:
        raise AnalyticsError(
            "topic_count", f"Choose between 1 and {maximum} topics for this selection."
        )
    model = NMF(
        n_components=options.topic_count,
        init="nndsvda",
        random_state=options.seed,
        max_iter=500,
    )
    with warnings.catch_warnings(record=True) as caught:
        warnings.simplefilter("always", ConvergenceWarning)
        mixtures = model.fit_transform(matrix)
    if np.any(model.components_.sum(axis=1) == 0):
        raise AnalyticsError(
            "topic_count",
            "This topic count produced empty themes. "
            "Choose fewer topics or include more varied dialogue.",
        )
    totals = mixtures.sum(axis=1)
    modeled = totals > 0
    mixtures = mixtures[modeled] / totals[modeled, None]
    units = [unit for unit, keep in zip(units, modeled, strict=True) if keep]
    if not units:
        raise AnalyticsError(
            "no_vocabulary", "The model could not represent this selection."
        )
    details = provenance(
        prepared,
        options,
        "tfidf-unicode-1-2gram-20000-english-stopwords;nmf-nndsvda-500;row-normalized",
    )
    topic_weights = {}
    summaries = []
    for index, components in enumerate(model.components_):
        topic_id = f"topic-{index + 1}"
        order = np.argsort(-components, kind="stable")
        normalized_terms = components / components.sum()
        keywords = [str(words[word]) for word in order[:6] if components[word] > 0]
        members = [
            Member(
                ref=unit.ref,
                title=unit.title,
                timestamps=unit.timestamps,
                first_message_id=unit.first_message_id,
                weight=float(mixtures[row, index]),
            )
            for row, unit in enumerate(units)
            if mixtures[row, index] > 0
        ]
        members.sort(key=lambda member: -(member.weight or 0))
        topic_weights[topic_id] = [float(weight) for weight in mixtures[:, index]]
        summaries.append(
            Topic(
                id=topic_id,
                label=" · ".join(keywords[:3]),
                keywords=keywords,
                terms=[
                    TopicTerm(
                        term=str(words[word]), weight=float(normalized_terms[word])
                    )
                    for word in order[:25]
                    if normalized_terms[word] > 0
                ],
                weighted_units=float(mixtures[:, index].sum()),
                representative_units=[member.ref for member in members[:3]],
            )
        )
    coverage = prepared.coverage.model_copy(
        update={
            "analysed_units": len(units),
            "unusable_units": len(prepared.units) - len(units),
        }
    )
    notices = [
        "Topic weights describe overlapping mixtures and sum to one per analysed unit."
    ]
    if caught:
        notices.append(
            "NMF reached its iteration limit. Inspect the themes before using them."
        )
    result = TopicResult(
        run_id=details.run_id,
        unit=options.unit,
        text=options.text,
        topics=summaries,
        units=[
            Member(
                ref=unit.ref,
                title=unit.title,
                timestamps=unit.timestamps,
                first_message_id=unit.first_message_id,
            )
            for unit in units
        ],
        topic_weights=topic_weights,
        coverage=coverage,
        provenance=details,
        warnings=notices,
    )
    result.charts = {"summary": result.table(), "timeline": result.timeline()}
    result.charts.update(
        {
            f"wordcloud:{topic.id}": result.wordcloud(topic.id).result
            for topic in result.topics
        }
    )
    return result


def clusters(
    prepared: PreparedAnalysis, options: AnalysisOptions, batch: EmbeddingBatch | None
) -> ClusterResult:
    if batch is None:
        raise AnalyticsError(
            "embeddings_required",
            "Clustering needs Mash's installed "
            "local embedding model. Run mash models install first.",
        )
    if not prepared.units:
        raise AnalyticsError(
            "empty_analysis", "The selection contains no usable dialogue."
        )
    by_id = {vector.fingerprint: vector.values for vector in batch.vectors}
    expected = {unit.fingerprint for unit in prepared.units}
    if len(by_id) != len(batch.vectors) or by_id.keys() != expected:
        raise AnalyticsError(
            "invalid_embeddings", "Embedding identities differ from the selected units."
        )
    if any(len(values) != batch.dimensions for values in by_id.values()):
        raise AnalyticsError(
            "invalid_embeddings", "Embedding dimensions do not match the recipe."
        )
    vectors = np.array(
        [by_id[unit.fingerprint] for unit in prepared.units], dtype=np.float64
    )
    if not np.isfinite(vectors).all():
        raise AnalyticsError("invalid_embeddings", "Embedding values must be finite.")
    norms = np.linalg.norm(vectors, axis=1)
    usable = norms > 0
    vectors = vectors[usable] / norms[usable, None]
    units = [unit for unit, keep in zip(prepared.units, usable, strict=True) if keep]
    if not units:
        raise AnalyticsError(
            "invalid_embeddings", "No nonzero embeddings were available."
        )
    if options.group_count == "auto":
        minimum = min(5, max(2, len(units)))
        labels = (
            HDBSCAN(
                min_cluster_size=minimum,
                min_samples=minimum,
                metric="euclidean",
                n_jobs=1,
                copy=True,
            ).fit_predict(vectors)
            if len(units) >= 2
            else np.array([-1])
        )
        algorithm = (
            f"hdbscan-euclidean-normalized;min_cluster_size={minimum};"
            f"min_samples={minimum}"
        )
        if len(set(labels) - {-1}) > 50:
            raise AnalyticsError(
                "group_count",
                "Automatic grouping found more than 50 groups. "
                "Narrow the selection or choose a fixed group count.",
            )
    else:
        distinct = len(np.unique(vectors, axis=0))
        if options.group_count > distinct:
            raise AnalyticsError(
                "group_count",
                f"Choose between 1 and {min(distinct, 50)} "
                "groups for the distinct usable embeddings.",
            )
        labels = KMeans(
            n_clusters=options.group_count,
            random_state=options.seed,
            n_init=10,
            max_iter=300,
        ).fit_predict(vectors)
        algorithm = "kmeans-normalized;n_init=10;max_iter=300"
    coordinates = np.zeros((len(units), 2))
    if len(units) > 1 and np.any(np.ptp(vectors, axis=0)):
        dimensions = min(2, len(units), batch.dimensions)
        coordinates[:, :dimensions] = PCA(
            n_components=dimensions, svd_solver="full"
        ).fit_transform(vectors)
    details = provenance(
        prepared,
        options,
        algorithm
        + ";projection=pca-full;labels=tfidf-unicode-1-2gram-20000-english-stopwords",
    )
    details.embedding_recipe = batch.recipe
    details.embedding_model = batch.model
    details.device = batch.device
    summaries = []
    members = [
        Member(
            ref=unit.ref,
            title=unit.title,
            timestamps=unit.timestamps,
            first_message_id=unit.first_message_id,
            cluster_id=f"group-{int(labels[row]) + 1}" if labels[row] >= 0 else None,
            ungrouped_reason="density_noise" if labels[row] < 0 else None,
            x=float(coordinates[row, 0]),
            y=float(coordinates[row, 1]),
        )
        for row, unit in enumerate(units)
    ]
    representative_order = list(range(len(units)))
    for label in sorted(set(labels) - {-1}):
        indices = np.flatnonzero(labels == label)
        keywords: list[str] = []
        try:
            matrix, words = vocabulary([units[index].content for index in indices])
            scores = np.asarray(matrix.sum(axis=0)).ravel()
            keywords = [
                str(words[index]) for index in np.argsort(-scores, kind="stable")[:6]
            ]
        except AnalyticsError:
            pass  # Embedding groups remain meaningful when keyword extraction is empty.
        center = vectors[indices].mean(axis=0)
        ranked = sorted(
            indices, key=lambda index: float(np.linalg.norm(vectors[index] - center))
        )
        for rank, index in enumerate(ranked):
            representative_order[index] = rank
        summaries.append(
            Cluster(
                id=f"group-{int(label) + 1}",
                label=" · ".join(keywords[:3]) or f"Group {int(label) + 1}",
                keywords=keywords,
                unit_count=len(indices),
                representative_units=[units[index].ref for index in ranked[:3]],
            )
        )
    coverage = prepared.coverage.model_copy(
        update={
            "analysed_units": len(units),
            "unusable_units": len(prepared.units) - len(units),
        }
    )
    result = ClusterResult(
        run_id=details.run_id,
        unit=options.unit,
        text=options.text,
        clusters=summaries,
        ungrouped_count=int((labels < 0).sum()),
        membership=[
            member
            for index, member in sorted(
                enumerate(members),
                key=lambda item: (
                    item[1].cluster_id or "",
                    representative_order[item[0]],
                ),
            )
        ],
        coverage=coverage,
        provenance=details,
        warnings=["Fixed group counts partition every usable unit."]
        if options.group_count != "auto"
        else ["Automatic grouping may leave distinct conversations ungrouped."],
    )
    result.charts = {"summary": result.table(), "map": result.map(seed=options.seed)}
    return result

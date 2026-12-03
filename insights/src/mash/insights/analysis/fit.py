"""Local semantic clustering, independent from its map projection."""

import numpy as np
from sklearn.cluster import HDBSCAN, KMeans
from sklearn.decomposition import PCA
from sklearn.manifold import TSNE

from ..errors import AnalyticsError
from .cleaning import display_mask
from .fit_common import provenance, vocabulary
from .models import (
    AnalysisOptions,
    Cluster,
    EmbeddingBatch,
    Member,
    PreparedAnalysis,
    Projection,
)
from .qualification import signature
from .results import ClusterResult
from .semantic import semantic_inputs
from .topic_fit import topics as topics


def project(vectors, options: AnalysisOptions, dimensions: int):
    settings = Projection(method=options.controls.projection, seed=options.seed)
    coordinates = np.zeros((len(vectors), 2))
    if len(vectors) <= 1 or not np.any(np.ptp(vectors, axis=0)):
        return coordinates, settings
    if options.controls.projection == "tsne":
        settings.perplexity = float(min(30, max(1, (len(vectors) - 1) / 3)))
        coordinates = TSNE(
            n_components=2,
            perplexity=settings.perplexity,
            random_state=options.seed,
            init="random",
            learning_rate="auto",
            max_iter=1000,
            n_jobs=1,
        ).fit_transform(vectors)
    else:
        count = min(2, len(vectors), dimensions)
        coordinates[:, :count] = PCA(
            n_components=count, svd_solver="full"
        ).fit_transform(vectors)
    return coordinates, settings


def clusters(
    prepared: PreparedAnalysis, options: AnalysisOptions, batch: EmbeddingBatch | None
) -> ClusterResult:
    if batch is None:
        raise AnalyticsError(
            "embeddings_required",
            "Clustering needs Mash's installed local embedding model. "
            "Run mash models install first.",
        )
    if not prepared.units:
        raise AnalyticsError(
            "empty_analysis", "The selection contains no usable dialogue."
        )
    original = prepared
    prepared, vectors, _, excluded = semantic_inputs(prepared, options, batch)
    units = prepared.units
    if options.group_count == "auto":
        minimum = options.controls.min_cluster_size or min(5, max(2, len(units)))
        samples = options.controls.min_samples or minimum
        if units and (
            (options.controls.min_cluster_size is not None and minimum > len(units))
            or (options.controls.min_samples is not None and samples > len(units))
        ):
            raise AnalyticsError(
                "cluster_size",
                "Density settings exceed the usable selected sample; "
                "lower them or include more chats.",
            )
        labels = (
            HDBSCAN(
                min_cluster_size=minimum,
                min_samples=samples,
                metric="euclidean",
                n_jobs=1,
                copy=True,
            ).fit_predict(vectors)
            if len(units) >= 2
            else np.full(len(units), -1)
        )
        algorithm = (
            f"hdbscan-euclidean-normalized;min_cluster_size={minimum};"
            f"min_samples={samples}"
        )
        if len(set(labels) - {-1}) > 50:
            raise AnalyticsError(
                "group_count",
                "Automatic grouping found more than 50 groups. "
                "Narrow the selection or choose a fixed group count.",
            )
    else:
        distinct = len(np.unique(vectors, axis=0))
        if units and options.group_count > distinct:
            raise AnalyticsError(
                "group_count",
                f"Choose between 1 and {min(distinct, 50)} "
                "groups for the distinct usable embeddings.",
            )
        labels = (
            KMeans(
                n_clusters=options.group_count,
                random_state=options.seed,
                n_init=10,
                max_iter=300,
            ).fit_predict(vectors)
            if units
            else np.array([], dtype=int)
        )
        algorithm = "kmeans-normalized;n_init=10;max_iter=300"
    coordinates, projection = project(vectors, options, batch.dimensions)
    details = provenance(
        original,
        options,
        algorithm + f";projection={projection.method};"
        "labels=tfidf-unicode-1-2gram-20000-english-stopwords",
    )
    details.embedding_recipe = batch.recipe
    details.embedding_model = batch.model
    details.device = batch.device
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
    summaries = []
    for label in sorted(set(labels) - {-1}):
        indices = np.flatnonzero(labels == label)
        contents = [units[index].content for index in indices]
        keywords: list[str] = []
        try:
            matrix, words = vocabulary(contents)
            scores = np.asarray(matrix.sum(axis=0)).ravel()
            allowed = display_mask(list(words), contents, options.controls)
            keywords = [
                str(words[index])
                for index in np.argsort(-scores, kind="stable")
                if allowed[index]
            ][:6]
        except AnalyticsError as error:
            if error.code != "no_vocabulary":
                raise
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
                signature=signature(
                    algorithm, [units[index] for index in indices], [1.0] * len(indices)
                ),
            )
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
        coverage=prepared.coverage.model_copy(
            update={"analysed_units": len(units), "unusable_units": 0}
        ),
        provenance=details,
        warnings=["Fixed group counts partition every usable unit."]
        if options.group_count != "auto"
        else ["Automatic grouping may leave distinct conversations ungrouped."],
        projection=projection,
        focus_excluded=excluded,
        preparation_changes=prepared.preparation_changes,
    )
    if not units:
        result.warnings.append("No selected chats meet the semantic focus threshold.")
    return result.with_presentation()

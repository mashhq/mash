"""Local semantic clustering, independent from its map projection."""

from importlib.metadata import version
from typing import Literal

import numpy as np
from sklearn.cluster import HDBSCAN, KMeans
from sklearn.decomposition import PCA
from sklearn.manifold import TSNE

from ..errors import AnalyticsError
from .cluster_labels import keywords
from .fit_common import STOP_WORDS_VERSION, provenance
from .fit_common import vocabulary as vocabulary
from .manifold import reduce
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
from .semantic import member, semantic_inputs
from .topic_fit import topics as topics


def project(vectors, options: AnalysisOptions, dimensions: int):
    settings = Projection(method=options.controls.projection, seed=options.seed)
    coordinates = np.zeros((len(vectors), 2))
    if len(vectors) <= 1 or not np.any(np.ptp(vectors, axis=0)):
        settings.fitted = False
        settings.reason = (
            "insufficient_units" if len(vectors) <= 1 else "insufficient_variation"
        )
        return coordinates, settings
    if options.controls.projection == "umap":
        if len(vectors) < 3:
            settings.fitted = False
            settings.reason = "insufficient_units"
            return coordinates, settings
        coordinates, _ = reduce(vectors, 2, options.seed)
    elif options.controls.projection == "tsne":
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
    ungrouped_reason: Literal[
        "density_noise", "insufficient_units", "insufficient_variation"
    ] = "density_noise"
    if options.group_count == "auto":
        semantic = options.controls.cluster_algorithm == "semantic"
        minimum = options.controls.min_cluster_size or (
            5 if semantic else min(5, max(2, len(units)))
        )
        samples = options.controls.min_samples or (3 if semantic else minimum)
        if units and (
            (options.controls.min_cluster_size is not None and minimum > len(units))
            or (options.controls.min_samples is not None and samples > len(units))
        ):
            raise AnalyticsError(
                "cluster_size",
                "Density settings exceed the usable selected sample; "
                "lower them or include more chats.",
            )
        fitting = vectors
        reduction = ""
        enough_support = len(units) >= 2
        if semantic:
            enough_support = len(units) >= max(5, minimum, samples)
            varied = len(np.unique(vectors, axis=0)) >= 2
            if enough_support and varied:
                fitting, reduction = reduce(vectors, 5, options.seed)
            else:
                enough_support = False
                reason = (
                    "insufficient_variation" if not varied else "insufficient_units"
                )
                ungrouped_reason = reason
                reduction = f"umap-5-skipped={reason}"
        labels = (
            HDBSCAN(
                min_cluster_size=minimum,
                min_samples=samples,
                metric="euclidean",
                n_jobs=1,
                copy=True,
            ).fit_predict(fitting)
            if enough_support
            else np.full(len(units), -1)
        )
        algorithm = (
            f"hdbscan-euclidean-{'umap5' if semantic else 'normalized'};"
            f"min_cluster_size={minimum};"
            f"min_samples={samples}"
        )
        if semantic:
            algorithm = reduction + ";" + algorithm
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
    projection_recipe = f"projection={projection.method};"
    if projection.method == "umap":
        projection_recipe += (
            f"umap_version={version('umap-learn')};"
            f"dimensions=2;metric=cosine;neighbors={min(15, max(0, len(units) - 1))};"
            f"min_dist=0;init=random;seed={options.seed};n_jobs=1;"
            f"compatibility_layout=true;fitted={str(projection.fitted).lower()};"
            f"reason={projection.reason or 'none'};"
        )
    details = provenance(
        original,
        options,
        algorithm
        + ";"
        + projection_recipe
        + "labels=grouped-tfidf-sublinear-unicode-1-2gram-20000-"
        + f"{STOP_WORDS_VERSION}-stopwords",
    )
    details.embedding_recipe = batch.recipe
    details.embedding_model = batch.model
    details.device = batch.device
    if options.controls.cluster_algorithm == "semantic" or projection.method == "umap":
        details.software["umap-learn"] = version("umap-learn")
    members = [
        Member(
            ref=unit.ref,
            title=unit.title,
            timestamps=unit.timestamps,
            first_message_id=unit.first_message_id,
            context_refs=unit.context_refs,
            project=unit.project,
            project_known=True,
            cluster_id=f"group-{int(labels[row]) + 1}" if labels[row] >= 0 else None,
            ungrouped_reason=ungrouped_reason if labels[row] < 0 else None,
            x=float(coordinates[row, 0]),
            y=float(coordinates[row, 1]),
        )
        for row, unit in enumerate(units)
    ]
    representative_order = list(range(len(units)))
    summaries = []
    group_keywords = keywords(units, labels, options.controls)
    for label in sorted(set(labels) - {-1}):
        indices = np.flatnonzero(labels == label)
        words = group_keywords[label]
        center = vectors[indices].mean(axis=0)
        ranked = sorted(
            indices, key=lambda index: float(np.linalg.norm(vectors[index] - center))
        )
        for rank, index in enumerate(ranked):
            representative_order[index] = rank
        summaries.append(
            Cluster(
                id=f"group-{int(label) + 1}",
                label=" · ".join(words[:3]) or f"Group {int(label) + 1}",
                keywords=words,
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
        warnings=prepared.warnings
        + (
            ["Fixed group counts partition every usable unit."]
            if options.group_count != "auto"
            else ["Automatic grouping may leave distinct conversations ungrouped."]
        ),
        projection=projection,
        focus_excluded=excluded,
        preparation_changes=prepared.preparation_changes,
        acknowledgement_excluded=[
            member(unit) for unit in original.acknowledgement_excluded
        ],
    )
    if not units:
        result.warnings.append("No selected chats meet the semantic focus threshold.")
    return result.with_presentation()

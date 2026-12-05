"""Validate installed embeddings and apply explicit local semantic guidance."""

import numpy as np

from ..errors import AnalyticsError
from .models import (
    AnalysisOptions,
    EmbeddingBatch,
    Member,
    PreparedAnalysis,
    ScoredMember,
)


def member(unit) -> Member:
    return Member(
        ref=unit.ref,
        title=unit.title,
        timestamps=unit.timestamps,
        first_message_id=unit.first_message_id,
        project=unit.project,
        project_known=True,
        context_refs=unit.context_refs,
    )


def semantic_inputs(
    prepared: PreparedAnalysis, options: AnalysisOptions, batch: EmbeddingBatch | None
):
    if batch is None:
        raise AnalyticsError(
            "embeddings_required",
            "This analysis needs Mash's installed local embedding model. "
            "Run mash models install first.",
        )
    items = [*prepared.units, *prepared.guidance]
    by_id = {vector.fingerprint: vector.values for vector in batch.vectors}
    expected = {item.fingerprint for item in items}
    if (
        len(by_id) != len(batch.vectors)
        or len(expected) != len(items)
        or by_id.keys() != expected
    ):
        raise AnalyticsError(
            "invalid_embeddings",
            "Embedding identities differ from the selected units and guidance.",
        )
    if any(len(values) != batch.dimensions for values in by_id.values()):
        raise AnalyticsError(
            "invalid_embeddings", "Embedding dimensions do not match the recipe."
        )
    vectors = np.array(
        [by_id[item.fingerprint] for item in items], dtype=np.float64
    ).reshape(len(items), batch.dimensions)
    if not np.isfinite(vectors).all():
        raise AnalyticsError("invalid_embeddings", "Embedding values must be finite.")
    norms = np.linalg.norm(vectors, axis=1)
    if np.any(norms == 0):
        raise AnalyticsError("invalid_embeddings", "Embedding vectors must be nonzero.")
    vectors = vectors / norms[:, None]
    guidance = {
        item.key: vectors[len(prepared.units) + index]
        for index, item in enumerate(prepared.guidance)
    }
    vectors = vectors[: len(prepared.units)]
    excluded = []
    focus = options.controls.focus
    if focus is not None:
        scores = np.clip(vectors @ guidance["focus"], -1, 1)
        keep = scores >= focus.min_similarity
        excluded = [
            ScoredMember(member=member(unit), similarity=float(score))
            for unit, score, included in zip(prepared.units, scores, keep, strict=True)
            if not included
        ]
        prepared = prepared.model_copy(
            update={
                "units": [
                    unit
                    for unit, included in zip(prepared.units, keep, strict=True)
                    if included
                ],
                "coverage": prepared.coverage.model_copy(
                    update={"focus_excluded_units": len(excluded)}
                ),
            }
        )
        vectors = vectors[keep]
    return prepared, vectors, guidance, excluded


def category_vectors(options: AnalysisOptions, guidance):
    centers = []
    for category in options.controls.categories:
        keys = [
            f"category:{category.id}:description",
            *[
                f"category:{category.id}:example:{index}"
                for index in range(len(category.examples))
            ],
        ]
        center = np.mean([guidance[key] for key in keys], axis=0)
        norm = np.linalg.norm(center)
        if norm <= np.finfo(float).eps:
            raise AnalyticsError(
                "invalid_category",
                "Category examples produce a zero centroid; "
                "revise their description or examples.",
            )
        centers.append(center / norm)
    return np.asarray(centers)

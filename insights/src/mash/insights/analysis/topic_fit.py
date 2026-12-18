"""Explicit BERTopic fitting and supplied semantic categories."""

from importlib.metadata import version

import numpy as np

from ..errors import AnalyticsError
from .fit_common import (
    provenance,
    terms,
    vocabulary,
)
from .models import AnalysisOptions, EmbeddingBatch, PreparedAnalysis, Topic
from .qualification import qualify
from .results import TopicResult
from .semantic import category_vectors, member, semantic_inputs


def supplied(prepared: PreparedAnalysis, options: AnalysisOptions, vectors, guidance):
    scores = np.clip(vectors @ category_vectors(options, guidance).T, -1, 1)
    summaries = []
    for index, category in enumerate(options.controls.categories):
        weights = scores[:, index]
        support = qualify(prepared.units, weights, options, categories=True)
        selected = [
            row
            for row, weight in enumerate(weights)
            if weight > 0 and weight >= support.threshold
        ]
        selected.sort(key=lambda row: -float(weights[row]))
        contents = [prepared.units[row].content for row in selected]
        keywords, measured = [], []
        if contents:
            try:
                matrix, words = vocabulary(contents)
                components = np.asarray(matrix.T @ weights[selected]).ravel()
                keywords, measured = terms(components, words, contents, options)
            except AnalyticsError as error:
                if error.code != "no_vocabulary":
                    raise
        summaries.append(
            Topic(
                id=category.id,
                label=category.name,
                label_method="supplied",
                keywords=keywords,
                terms=measured,
                weighted_units=None,
                matched_units=len(selected),
                representative_units=[prepared.units[row].ref for row in selected[:3]],
                qualification=support,
                signature=f"category:{category.id}",
            )
        )
    return (
        prepared.units,
        scores,
        summaries,
        "cosine-normalized;category-centroid-v1;equal-description-examples",
        [
            "Category scores are cosine similarities. "
            "A chat may match several categories."
        ],
    )


def topics(
    prepared: PreparedAnalysis,
    options: AnalysisOptions,
    batch: EmbeddingBatch | None = None,
) -> TopicResult:
    options.refuse_retired_topic_model()
    if not prepared.units:
        raise AnalyticsError(
            "empty_analysis", "The selection contains no usable dialogue."
        )
    original = prepared
    excluded = []
    vectors, guidance = None, {}
    if options.needs_embeddings():
        prepared, vectors, guidance, excluded = semantic_inputs(
            prepared, options, batch
        )
    if options.controls.categories:
        units, weights, summaries, algorithm, notices = supplied(
            prepared, options, vectors, guidance
        )
    elif prepared.units and options.controls.topic_algorithm == "bertopic":
        from .bertopic_fit import discover as semantic_topics

        assert vectors is not None
        units, weights, summaries, algorithm, notices = semantic_topics(
            prepared, options, vectors
        )
    else:
        units, weights, summaries = [], np.empty((0, 0)), []
        algorithm, notices = (
            options.controls.topic_algorithm,
            ["No selected chats meet the semantic focus threshold."],
        )
    details = provenance(original, options, algorithm)
    assignment = (
        options.controls.topic_algorithm == "bertopic"
        and not options.controls.categories
    )
    if assignment and prepared.units:
        details.software["bertopic"] = version("bertopic")
        if options.topic_count == "auto":
            details.software["umap-learn"] = version("umap-learn")
    if batch is not None:
        details.embedding_recipe, details.embedding_model, details.device = (
            batch.recipe,
            batch.model,
            batch.device,
        )
    classified = np.zeros(len(units), dtype=bool)
    for index, topic in enumerate(summaries):
        support = topic.qualification
        if support is not None and support.status == "qualified":
            classified |= (weights[:, index] > 0) & (
                weights[:, index] >= support.threshold
            )
    unclassified = [
        member(unit)
        for unit, matched in zip(units, classified, strict=True)
        if not matched
    ]
    coverage = prepared.coverage.model_copy(
        update={
            "analysed_units": len(units),
            "unusable_units": len(prepared.units) - len(units),
            "unclassified_units": len(unclassified),
        }
    )
    result = TopicResult(
        run_id=details.run_id,
        unit=options.unit,
        text=options.text,
        topics=summaries,
        units=[member(unit) for unit in units],
        topic_weights={
            topic.id: [float(value) for value in weights[:, index]]
            for index, topic in enumerate(summaries)
        },
        coverage=coverage,
        provenance=details,
        warnings=prepared.warnings + notices,
        score_kind=(
            "cosine_similarity"
            if options.controls.categories
            else "assignment"
            if assignment
            else "mixture"
        ),
        unclassified=unclassified,
        focus_excluded=excluded,
        preparation_changes=prepared.preparation_changes,
        acknowledgement_excluded=[
            member(unit) for unit in original.acknowledgement_excluded
        ],
    )
    return result.with_presentation()

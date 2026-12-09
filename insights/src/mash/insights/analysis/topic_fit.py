"""Discovered lexical themes and explicitly supplied semantic categories."""

import warnings
from importlib.metadata import version

import numpy as np
from numpy.typing import NDArray
from scipy.sparse import csr_matrix
from sklearn.decomposition import NMF, LatentDirichletAllocation
from sklearn.exceptions import ConvergenceWarning
from sklearn.metrics.pairwise import cosine_similarity

from ..errors import AnalyticsError
from .fit_common import (
    broad_topics,
    distinctive_labels,
    document_limits,
    provenance,
    terms,
    vocabulary,
    vocabulary_recipe,
)
from .models import AnalysisOptions, EmbeddingBatch, PreparedAnalysis, Topic
from .qualification import qualify, signature
from .results import TopicResult
from .semantic import category_vectors, member, semantic_inputs


def nmf_supported(
    matrix: csr_matrix,
    mixtures: NDArray[np.float64],
    components: NDArray[np.float64],
) -> NDArray[np.bool_]:
    """Require a resolvable squared-error improvement over a zero reconstruction."""
    input_squared_norm = np.asarray(matrix.multiply(matrix).sum(axis=1)).ravel()
    input_component_products = matrix @ components.T
    reconstruction_component_products = mixtures @ (components @ components.T)
    improvement = np.sum(
        mixtures * (2 * input_component_products - reconstruction_component_products),
        axis=1,
    )
    # ||x||² - ||x - WH||² = 2<x, WH> - ||WH||² avoids subtracting near-equal
    # residuals. Below one relative float64 epsilon the fit cannot resolve an
    # improvement over zero. This also survives reciprocal rescaling of W and H.
    return improvement > np.finfo(np.float64).eps * input_squared_norm


def discover(prepared: PreparedAnalysis, options: AnalysisOptions):
    if options.topic_count == "auto":
        raise AnalyticsError("topic_count", "Automatic topic count requires BERTopic.")
    contents = [unit.content for unit in prepared.units]
    lda = options.controls.topic_algorithm == "lda"
    limits = document_limits(len(contents))
    matrix, words = vocabulary(contents, counts=lda, limits=limits)
    usable = np.asarray(matrix.getnnz(axis=1)).ravel() > 0
    matrix = matrix[usable]
    units = [unit for unit, keep in zip(prepared.units, usable, strict=True) if keep]
    maximum = min(len(units), len(words), 50)
    if options.topic_count > maximum:
        raise AnalyticsError(
            "topic_count", f"Choose between 1 and {maximum} topics for this selection."
        )
    model = (
        LatentDirichletAllocation(
            n_components=options.topic_count,
            learning_method="batch",
            random_state=options.seed,
            max_iter=50,
            n_jobs=1,
        )
        if lda
        else NMF(
            n_components=options.topic_count,
            init="nndsvda",
            random_state=options.seed,
            max_iter=500,
        )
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
    supported = (
        totals > 0 if lda else nmf_supported(matrix, mixtures, model.components_)
    )
    # Retain unsupported NMF inputs as zero-weight Other units with source evidence.
    modeled = totals > 0 if lda else np.ones(len(units), dtype=bool)
    mixtures = np.divide(
        mixtures,
        totals[:, None],
        out=np.zeros_like(mixtures),
        where=supported[:, None],
    )[modeled]
    evidence = cosine_similarity(matrix[modeled], model.components_)
    units = [unit for unit, keep in zip(units, modeled, strict=True) if keep]
    algorithm = vocabulary_recipe(counts=lda, limits=limits) + (
        ";lda-batch-50;distinctive-labels-v1;broad-last-2.5x-v1;row-normalized"
        if lda
        else ";nmf-nndsvda-500;nmf-zero-baseline-eps-v1;distinctive-labels-v1;"
        "broad-last-2.5x-v1;row-normalized"
    )
    # List broad catch-all themes last, after the themes that name a subject.
    broad = broad_topics(mixtures)
    order = sorted(range(len(broad)), key=lambda column: (bool(broad[column]), column))
    broad, mixtures, evidence = broad[order], mixtures[:, order], evidence[:, order]
    fitted = model.components_[order]
    labels = distinctive_labels(fitted, words, contents, options)
    summaries = []
    for index, components in enumerate(fitted):
        weights = mixtures[:, index]
        support = qualify(units, weights, options)
        keywords, measured = terms(components, words, contents, options)
        ranked = sorted(range(len(units)), key=lambda row: -float(evidence[row, index]))
        summaries.append(
            Topic(
                id=f"topic-{index + 1}",
                label=f"Broad: {labels[index]}" if broad[index] else labels[index],
                keywords=keywords,
                terms=measured,
                weighted_units=float(weights.sum()),
                representative_units=[
                    units[row].ref
                    for row in ranked
                    if weights[row] > 0 and weights[row] >= support.threshold
                ][:3],
                qualification=support,
                signature=signature(algorithm, units, weights),
            )
        )
    notices = [
        "Topic weights describe overlapping mixtures and sum to one "
        "per supported unit.",
        "Supporting examples are chosen by how closely their wording "
        "matches each theme.",
    ]
    if broad.any():
        notices.append(
            "Themes marked Broad each hold over 2.5 times an even share of the "
            "topic weight. They usually collect general conversation rather than "
            "one subject, so they are listed last; check their supporting dialogue."
        )
    if not lda and not supported.all():
        unassigned_count = int((~supported).sum())
        unit_label = options.unit + ("s" if unassigned_count != 1 else "")
        notices.append(
            "Too little topic evidence to assign a theme to "
            f"{unassigned_count} {unit_label}. "
            "Their original messages remain available as unclassified."
        )
    if caught:
        notices.append(
            f"{options.controls.topic_algorithm.upper()} reached its iteration limit. "
            "Inspect the themes before using them."
        )
    return units, mixtures, summaries, algorithm, notices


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
    elif prepared.units:
        units, weights, summaries, algorithm, notices = discover(prepared, options)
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

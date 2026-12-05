"""Immutable post-fit topic aggregation with explicit derivation provenance."""

from __future__ import annotations

import hashlib
import math
from collections import defaultdict
from collections.abc import Sequence
from datetime import UTC, datetime
from typing import TYPE_CHECKING

import numpy as np
import orjson

from ..errors import AnalyticsError
from .fit_common import ranked_terms
from .models import Topic, TopicMerge, TopicTerm
from .qualification import qualify, signature
from .result_common import presentation_for
from .topic_other import topic_memberships

if TYPE_CHECKING:
    from .results import TopicResult


def selected_topics(result: TopicResult, topic_ids: Sequence[str]) -> list[Topic]:
    if isinstance(topic_ids, str) or not 2 <= len(topic_ids) <= 50:
        raise AnalyticsError("invalid_merge", "Select between two and fifty topics.")
    requested = set(topic_ids)
    if len(requested) != len(topic_ids):
        raise AnalyticsError("invalid_merge", "Select each topic only once.")
    selected = [topic for topic in result.topics if topic.id in requested]
    if len(selected) != len(requested):
        raise AnalyticsError(
            "unknown_topic", "A selected topic is absent from this run."
        )
    return selected


def validate_weights(result: TopicResult) -> None:
    if {topic.id for topic in result.topics} != result.topic_weights.keys():
        raise AnalyticsError("invalid_topics", "Topic identities differ from weights.")
    for weights in result.topic_weights.values():
        if len(weights) != len(result.units):
            raise AnalyticsError("invalid_topics", "Topic weights differ from units.")
        minimum = -1 if result.score_kind == "cosine_similarity" else 0
        if any(
            not math.isfinite(value) or not minimum <= value <= 1 for value in weights
        ):
            raise AnalyticsError(
                "invalid_topics", "Topic weights are outside their range."
            )
    if result.score_kind != "cosine_similarity":
        for weights in zip(*result.topic_weights.values(), strict=True):
            if math.fsum(weights) > 1 + 1e-8:
                raise AnalyticsError("invalid_topics", "Unit topic weights exceed one.")


def aggregate_terms(result: TopicResult, selected: list[Topic]) -> list[TopicTerm]:
    """Average stored term proportions by topic support without renormalizing.

    Only retained terms are available in a materialized result. Their missing
    vocabulary mass stays missing and no new model component is implied.
    """
    totals: dict[str, float] = defaultdict(float)
    support_total = 0.0
    for topic in selected:
        weights = result.topic_weights[topic.id]
        if result.score_kind == "mixture":
            strength = math.fsum(weights)
        else:
            threshold = topic.qualification.threshold if topic.qualification else 0
            strength = sum(weight > 0 and weight >= threshold for weight in weights)
        support_total += strength
        if math.fsum(term.weight for term in topic.terms) > 1 + 1e-8:
            raise AnalyticsError("invalid_topics", "Stored term weights exceed one.")
        for term in topic.terms:
            totals[term.term] += strength * term.weight
    if not support_total:
        return []
    ranked = sorted(totals.items(), key=lambda entry: (-entry[1], entry[0]))
    words = np.array([term for term, _ in ranked], dtype=str)
    weights = np.array([weight for _, weight in ranked], dtype=np.float64)
    order = ranked_terms(
        weights, words, [], result.provenance.request.controls, limit=25
    )
    return [
        TopicTerm(
            term=str(words[index]), weight=min(1.0, weights[index] / support_total)
        )
        for index in order
    ]


def merge_topics(
    original: TopicResult, topic_ids: Sequence[str], *, label: str
) -> TopicResult:
    """Aggregate stored memberships, leaving the original fit and sources intact.

    Mixture weights are summed. Exclusive assignments are united. Supplied
    category scores use the maximum selected cosine score, describing a union
    of categories rather than similarity to a newly fitted centroid.
    """
    if not isinstance(label, str) or not label.strip() or len(label) > 200:
        raise AnalyticsError(
            "invalid_merge", "Provide a nonblank label up to 200 characters."
        )
    selected = selected_topics(original, topic_ids)
    validate_weights(original)
    result = original.model_copy(deep=True)
    ids = [topic.id for topic in selected]
    aggregation = "maximum" if result.score_kind == "cosine_similarity" else "sum"
    digest = hashlib.sha256(
        orjson.dumps(["topic-merge-v1", result.run_id, ids, label, aggregation])
    ).hexdigest()
    topic_id = f"merged-{digest[:16]}"
    if topic_id in result.topic_weights:
        raise AnalyticsError(
            "invalid_merge", "The merged topic identity already exists."
        )
    columns = [result.topic_weights[topic.id] for topic in selected]
    if aggregation == "maximum":
        weights = [max(values) for values in zip(*columns, strict=True)]
    else:
        weights = [min(1.0, math.fsum(values)) for values in zip(*columns, strict=True)]
    support = qualify(
        result.units,
        weights,
        result.provenance.request,
        categories=result.score_kind == "cosine_similarity",
    )
    if (
        result.provenance.request.controls.qualification.min_projects
        and not support.projects_complete
    ):
        raise AnalyticsError(
            "project_metadata_unavailable",
            "This stored result lacks project evidence needed to qualify merged "
            "topics. Rerun the analysis before merging.",
        )
    terms = aggregate_terms(result, selected)
    ranked = sorted(range(len(weights)), key=lambda index: -weights[index])
    merged = Topic(
        id=topic_id,
        label=label,
        label_method="supplied",
        keywords=[term.term for term in terms[:6]],
        terms=terms,
        term_basis="merged_stored_terms",
        weighted_units=math.fsum(weights) if result.score_kind == "mixture" else None,
        matched_units=support.units if result.score_kind != "mixture" else None,
        representative_units=[
            result.units[index].ref
            for index in ranked
            if weights[index] > 0 and weights[index] >= support.threshold
        ][:3],
        signature=signature(f"topic-merge-v1;{aggregation}", result.units, weights),
        qualification=support,
    )
    result.topics = [topic for topic in result.topics if topic.id not in ids]
    result.topics.insert(original.topics.index(selected[0]), merged)
    result.topic_weights = {
        topic.id: weights if topic.id == topic_id else result.topic_weights[topic.id]
        for topic in result.topics
    }
    result.provenance.topic_merges.append(
        TopicMerge(
            parent_run_id=result.run_id,
            topic_ids=ids,
            merged_topic_id=topic_id,
            label=label,
            score_aggregation=aggregation,
        )
    )
    result.run_id = digest
    result.provenance.run_id = digest
    result.provenance.executed_at = datetime.now(UTC).isoformat()
    below_support, unassigned = topic_memberships(result)
    result.unclassified = [*below_support, *unassigned]
    result.coverage.unclassified_units = len(result.unclassified)
    result.warnings.append(
        "Merged topic terms are support-weighted averages of stored term weights. "
        "Terms outside the retained vocabulary are unavailable. Representative "
        "units are ranked by aggregated membership. "
        "Merging aggregates the existing fit."
    )
    if aggregation == "maximum":
        result.warnings.append(
            "Merged category scores use the maximum constituent cosine similarity. "
            "They describe matching any constituent category."
        )
    if not support.projects_complete:
        result.warnings.append(
            "Some stored members lack project metadata. The merged project's "
            "support count is a lower bound."
        )
    return result.with_presentation(presentation_for(original.charts, None))

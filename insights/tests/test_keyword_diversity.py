"""Displayed keyword diversity preserves fitted evidence and measured weights."""

import numpy as np
import pytest
from pydantic import ValidationError
from test_analysis import corpus as corpus
from test_controls import batch, category_controls

from mash import insights
from mash.insights.analysis.fit import clusters, topics
from mash.insights.analysis.fit_common import ranked_terms, terms
from mash.insights.analysis.models import AnalysisOptions
from mash.insights.analysis.selection import prepare


@pytest.mark.parametrize("value", [-0.01, 1.01, float("nan"), float("inf")])
def test_diversity_is_bounded(value):
    with pytest.raises(ValidationError):
        insights.AnalysisControls(keyword_diversity=value)


def test_zero_preserves_stable_weights_and_diversity_prefers_distinct_words():
    words = np.array(["modelling", "topic modelling", "modelling python", "charts"])
    scores = np.array([10.0, 9.0, 9.0, 8.0])
    base = AnalysisOptions(action="topics")
    keywords, measured = terms(scores, words, [], base)
    assert keywords == list(words)
    assert [term.weight for term in measured] == list(scores / scores.sum())
    for diversity in (0.6, 1.0):
        controls = insights.AnalysisControls(keyword_diversity=diversity)
        options = base.model_copy(update={"controls": controls})
        ranked, changed = terms(scores, words, [], options)
        assert ranked == ["modelling", "charts", "topic modelling", "modelling python"]
        assert {term.term: term.weight for term in measured} == {
            term.term: term.weight for term in changed
        }
        assert ranked_terms(scores, words, [], controls, limit=2) == [0, 3]
    assert np.array_equal(scores, [10, 9, 9, 8])


def test_exclusions_precede_diversity_and_empty_terms_are_valid():
    words = np.array(["topic modelling", "modelling", "charts", "zero"])
    scores = np.array([10.0, 9.0, 8.0, 0.0])
    controls = insights.AnalysisControls(
        keyword_diversity=1, label_exclude_terms=["topic"]
    )
    options = AnalysisOptions(action="topics", controls=controls)
    keywords, measured = terms(scores, words, [], options)
    assert keywords == ["modelling", "charts"]
    assert [term.weight for term in measured] == [9 / 27, 8 / 27]
    assert terms(np.zeros(4), words, [], options) == ([], [])
    controls.label_exclude_terms = ["topic", "modelling", "charts"]
    assert terms(scores, words, [], options) == ([], [])


def test_selection_limits_and_deterministic_ties():
    words = np.array([f"term{i}" for i in range(40)])
    scores = np.ones(40)
    options = AnalysisOptions(
        action="topics", controls=insights.AnalysisControls(keyword_diversity=1)
    )
    keywords, measured = terms(scores, words, [], options)
    assert keywords == list(words[:6])
    assert [term.term for term in measured] == list(words[:25])
    assert all(term.weight == 1 / 40 for term in measured)


@pytest.mark.parametrize("algorithm", ["nmf", "lda", "categories", "clusters"])
def test_diversity_preserves_fit_and_is_recorded(corpus, algorithm):
    controls = (
        category_controls()
        if algorithm == "categories"
        else insights.AnalysisControls(
            topic_algorithm="lda" if algorithm == "lda" else "nmf"
        )
    )
    clustering = algorithm == "clusters"
    options = AnalysisOptions(
        action="clusters" if clustering else "topics",
        group_count=3 if clustering else "auto",
        topic_count=3,
        controls=controls,
    )
    prepared = prepare(corpus, options)
    fit = clusters if clustering else topics
    before = fit(prepared, options, batch(prepared))
    controls = controls.model_copy(update={"keyword_diversity": 0.7})
    options = options.model_copy(update={"controls": controls})
    after = fit(prepare(corpus, options), options, batch(prepared))
    assert before.provenance.input_fingerprint == after.provenance.input_fingerprint
    assert after.provenance.request.controls.keyword_diversity == 0.7
    if clustering:
        assert isinstance(before, insights.ClusterResult)
        assert isinstance(after, insights.ClusterResult)
        assert before.membership == after.membership
        assert [group.signature for group in before.clusters] == [
            group.signature for group in after.clusters
        ]
        assert [group.keywords for group in before.clusters] != [
            group.keywords for group in after.clusters
        ]
    else:
        assert isinstance(before, insights.TopicResult)
        assert isinstance(after, insights.TopicResult)
        assert before.topic_weights == after.topic_weights
        assert [topic.signature for topic in before.topics] == [
            topic.signature for topic in after.topics
        ]
        assert [topic.keywords for topic in before.topics] != [
            topic.keywords for topic in after.topics
        ]

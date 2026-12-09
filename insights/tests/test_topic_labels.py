"""Theme vocabulary drops conversational filler and labels name distinct subjects."""

import numpy as np
import pytest

from mash.insights.analysis.fit_common import (
    broad_topics,
    distinctive_labels,
    document_limits,
    vocabulary,
    vocabulary_recipe,
)
from mash.insights.analysis.models import AnalysisOptions


def test_vocabulary_omits_conversational_filler():
    _, words = vocabulary(
        ["yeah I think we should just look at the qdrant index, ok sure"]
    )
    assert set(words) == {"qdrant", "index", "qdrant index"}


@pytest.mark.parametrize(
    ("count", "limits"), [(1, (1, 1.0)), (9, (1, 1.0)), (10, (1, 0.5)), (20, (2, 0.5))]
)
def test_document_limits_spare_small_selections(count, limits):
    assert document_limits(count) == limits


def test_document_limits_prune_rare_and_ubiquitous_terms():
    contents = [f"qdrant release{i} sqlite{i % 5}" for i in range(20)]
    _, words = vocabulary(contents, limits=document_limits(len(contents)))
    # "qdrant" is in every chat and each "release" term in one: neither names
    # a theme. Each "sqlite" term appears in four of twenty.
    assert set(words) == {f"sqlite{i}" for i in range(5)}


def test_recipe_records_stop_words_and_document_limits():
    assert vocabulary_recipe(counts=False, limits=(2, 0.5)) == (
        "tfidf-unicode-1-2gram-20000-english-conversational-v1-stopwords"
        "-mindf2-maxdf0.5"
    )
    assert vocabulary_recipe(counts=True, limits=None).startswith("count-")


def test_labels_prefer_terms_a_topic_does_not_share():
    words = np.array(["agent", "qdrant", "sqlite", "piano"])
    components = np.array(
        [
            [5.0, 3.0, 2.5, 0.0],  # "agent" is heavy everywhere
            [5.0, 0.0, 0.0, 3.0],
        ]
    )
    labels = distinctive_labels(components, words, [], AnalysisOptions(action="topics"))
    assert labels[0].split(" · ")[:2] == ["qdrant", "sqlite"]
    assert labels[1].split(" · ")[0] == "piano"


def test_broad_topics_hold_over_two_and_a_half_times_an_even_share():
    mixtures = np.array([[0.9, 0.05, 0.05, 0.0, 0.0, 0.0, 0.0, 0.0]] * 4)
    assert broad_topics(mixtures).tolist() == [True] + [False] * 7
    assert broad_topics(np.array([[0.9, 0.1, 0.0]])).tolist() == [True, False, False]
    assert not broad_topics(np.array([[1.0, 0.0]])).any()
    assert not broad_topics(np.zeros((2, 8))).any()

"""Leading topic evidence uses lexical alignment while memberships keep mixtures."""

import numpy as np
import pytest
from sklearn.decomposition import NMF, LatentDirichletAllocation
from sklearn.metrics.pairwise import cosine_similarity
from test_analysis import corpus as corpus

from mash import insights
from mash.insights.analysis.fit import topics
from mash.insights.analysis.fit_common import vocabulary
from mash.insights.analysis.models import AnalysisOptions
from mash.insights.analysis.qualification import signature
from mash.insights.analysis.selection import prepare


@pytest.mark.parametrize("algorithm", ["nmf", "lda"])
def test_representative_cosine_preserves_measured_memberships(corpus, algorithm):
    corpus.chats.append(corpus.chats[0].model_copy(update={"id": "weak"}))
    corpus.messages.append(
        corpus.messages[0].model_copy(
            update={
                "id": "weak",
                "chat_id": "weak",
                "turn_id": None,
                "content": "database",
            }
        )
    )
    options = AnalysisOptions(
        action="topics",
        topic_count=3,
        controls=insights.AnalysisControls(topic_algorithm=algorithm),
    )
    prepared = prepare(corpus, options)
    matrix, _ = vocabulary(
        [unit.content for unit in prepared.units], counts=algorithm == "lda"
    )
    model = (
        NMF(n_components=3, init="nndsvda", random_state=0, max_iter=500)
        if algorithm == "nmf"
        else LatentDirichletAllocation(
            n_components=3,
            learning_method="batch",
            random_state=0,
            max_iter=50,
            n_jobs=1,
        )
    )
    weights = model.fit_transform(matrix)
    weights /= weights.sum(axis=1)[:, None]
    evidence = cosine_similarity(matrix, model.components_)
    result = topics(prepared, options)
    for column, topic in enumerate(result.topics):
        assert result.topic_weights[topic.id] == pytest.approx(weights[:, column])
        assert topic.signature == signature(
            result.provenance.algorithm, prepared.units, weights[:, column]
        )
        ranked = sorted(
            [row for row in range(len(prepared.units)) if weights[row, column] > 0],
            key=lambda row: -evidence[row, column],
        )
        assert topic.representative_units == [
            prepared.units[row].ref for row in ranked[:3]
        ]
        members = result.members(topic.id).members
        member_weights = [
            member.weight for member in members if member.weight is not None
        ]
        assert len(member_weights) == len(members)
        assert member_weights == sorted(member_weights, reverse=True)
    database = max(
        result.topics,
        key=lambda topic: sum(
            term.weight for term in topic.terms if term.term == "database"
        ),
    )
    assert database.representative_units[0].chat_id in {"3", "4", "5"}
    assert any(
        topic.representative_units
        != [member.ref for member in result.members(topic.id).members[:3]]
        for topic in result.topics
    )
    if algorithm == "nmf":
        weak = next(
            i for i, unit in enumerate(result.units) if unit.ref.chat_id == "weak"
        )
        assert np.isclose(result.topic_weights[database.id][weak], 1)

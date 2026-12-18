"""Source-qualified representative order remains measured for supplied categories."""

from test_analysis import corpus as corpus
from test_controls import batch, category_controls

from mash.insights.analysis.fit import topics
from mash.insights.analysis.models import AnalysisOptions
from mash.insights.analysis.selection import prepare


def test_category_representatives_follow_measured_similarity_and_stable_source_order(
    corpus,
):
    options = AnalysisOptions(action="topics", controls=category_controls())
    prepared = prepare(corpus, options)
    result = topics(prepared, options, batch(prepared))
    for topic in result.topics:
        weights = result.topic_weights[topic.id]
        ranked = sorted(range(len(result.units)), key=lambda row: -weights[row])
        supported = [
            row
            for row in ranked
            if weights[row] >= options.controls.category_threshold and weights[row] > 0
        ]
        assert topic.representative_units == [
            result.units[row].ref for row in supported[:3]
        ]
        assert all(
            member.weight is not None for member in result.members(topic.id).members
        )
    assert {ref.chat_id for ref in result.topics[0].representative_units} == {
        "0",
        "1",
        "2",
    }
    assert {ref.chat_id for ref in result.topics[1].representative_units} == {
        "3",
        "4",
        "5",
    }

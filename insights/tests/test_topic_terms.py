import math

import orjson
import pytest
from pydantic import ValidationError

from mash.insights.analysis.fit import topics, vocabulary
from mash.insights.analysis.models import AnalysisOptions, Topic, TopicTerm
from mash.insights.analysis.results import TopicResult
from mash.insights.analysis.selection import prepare
from mash.insights.reports.models import Definition, SavedReport
from mash.insights.reports.store import ReportStore


def fit_topics(snapshot, content):
    snapshot.messages[0].content = content
    options = AnalysisOptions(action="topics", topic_count=1, seed=42)
    return topics(prepare(snapshot, options), options)


def test_terms_normalize_against_full_component_and_preserve_keywords(snapshot):
    content = " ".join(f"orchard{index:02}" for index in range(40))
    result = fit_topics(snapshot, content)
    topic = result.topics[0]
    assert len(topic.terms) == 25
    assert [term.term for term in topic.terms[:6]] == topic.keywords
    weights = [term.weight for term in topic.terms]
    assert weights == sorted(weights, reverse=True)
    assert all(math.isfinite(weight) and 0 < weight <= 1 for weight in weights)
    assert sum(weights) < 1
    # One component fitted to one document has the same normalized direction
    # as that document's TF-IDF vector, including terms beyond the retained 25.
    matrix, words = vocabulary([content])
    coefficients = matrix.toarray()[0]
    expected = dict(zip(words, coefficients / coefficients.sum(), strict=True))
    assert [term.weight for term in topic.terms] == pytest.approx(
        [expected[term.term] for term in topic.terms]
    )
    again = fit_topics(snapshot, content)
    assert again.topics == result.topics
    assert again.topic_weights == result.topic_weights


def test_small_vocabulary_has_only_measured_terms(snapshot):
    result = fit_topics(snapshot, "orchard")
    assert result.topics[0].terms == [TopicTerm(term="orchard", weight=1.0)]
    assert result.topics[0].keywords == ["orchard"]


@pytest.mark.parametrize("weight", [0.0, -0.1, 1.1, math.nan, math.inf, -math.inf])
def test_term_weight_boundary_rejects_invalid_values(weight):
    with pytest.raises(ValidationError):
        TopicTerm(term="orchard", weight=weight)


def test_term_boundary_rejects_empty_text_and_excess_terms(snapshot):
    with pytest.raises(ValidationError):
        TopicTerm(term="", weight=0.1)
    topic = fit_topics(snapshot, "orchard").topics[0].model_dump()
    topic["terms"] = [TopicTerm(term="orchard", weight=0.01).model_dump()] * 26
    with pytest.raises(ValidationError):
        Topic.model_validate(topic)


def test_older_materialized_results_leave_term_weights_absent(snapshot):
    original = fit_topics(snapshot, "orchard apple fruit")
    payload = original.model_dump(mode="json")
    for topic in payload["topics"]:
        del topic["terms"]
    restored = TopicResult.model_validate_json(orjson.dumps(payload))
    assert restored.topics[0].terms == []
    assert restored.topics[0].keywords == original.topics[0].keywords
    assert restored.topic_weights == original.topic_weights


def test_saved_definition_get_and_refreshed_result_preserve_terms(snapshot, tmp_path):
    result = fit_topics(snapshot, "orchard apple fruit")
    store = ReportStore(tmp_path)
    saved = store.save(Definition(name="Themes", analysis=result.provenance.request))
    fetched = store.get(saved.id)
    assert fetched.definition == saved.definition
    assert fetched.definition.analysis is not None
    refreshed_result = topics(
        prepare(snapshot, fetched.definition.analysis), fetched.definition.analysis
    )
    refreshed = store.complete_refresh(fetched.id, fetched.revision, refreshed_result)
    restored = SavedReport.model_validate_json(refreshed.model_dump_json())
    assert isinstance(restored.result, TopicResult)
    assert restored.result.topics[0].terms == result.topics[0].terms
    assert store.get(saved.id).result is None
    stored_definition = orjson.loads((tmp_path / f"{saved.id}.json").read_bytes())
    assert "result" not in stored_definition

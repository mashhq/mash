"""Word clouds publish measured term weights and a hint; renderers lay them out."""

from pathlib import Path

import orjson
import pytest
from category_fixture import batch, fit

from mash.insights.analysis.models import AnalysisRequest
from mash.insights.analysis.results import TopicResult
from mash.insights.analysis.selection import prepare
from mash.insights.analysis.worker import execute
from mash.insights.errors import AnalyticsError
from mash.insights.reports.models import SavedReport


@pytest.fixture
def themes(dataset):
    dataset.messages[0].content = "apple orchard harvest fruit apple orchard"
    return fit(dataset)


def test_cloud_retains_measured_terms_hint_and_source_evidence(themes):
    topic = themes.topics[0]
    cloud = themes.wordcloud(topic.id)
    assert themes.charts[f"wordcloud:{topic.id}"] == cloud
    assert [column.name for column in cloud.columns] == ["term", "weight", "topic_id"]
    assert cloud.rows == [[term.term, term.weight, topic.id] for term in topic.terms]
    assert cloud.visualization is not None
    assert cloud.visualization.type == "wordcloud"
    assert (cloud.visualization.x, cloud.visualization.y) == ("term", "weight")
    assert cloud.visualization.color == "topic_id"
    assert cloud.visualization.title == topic.label
    assert cloud.provenance.model_dump(exclude={"presentation"}) == (
        themes.provenance.model_dump(exclude={"presentation"})
    )
    assert "vega" not in cloud.model_dump()
    assert themes.members(topic.id).members[0].ref.source_id == "laptop"


def test_old_result_can_use_other_views_and_requests_rerun_for_cloud():
    historical = SavedReport.model_validate_json(
        (
            Path(__file__).parent / "fixtures" / "legacy_python_nmf_report.json"
        ).read_bytes()
    )
    assert isinstance(historical.result, TopicResult)
    payload = historical.result.model_dump(mode="json")
    payload["topics"][0].pop("terms")
    payload["charts"] = {}
    restored = TopicResult.model_validate_json(orjson.dumps(payload))
    assert restored.table().rows
    assert restored.timeline().rows
    with pytest.raises(AnalyticsError, match="Rerun this analysis"):
        restored.wordcloud(restored.topics[0].id)
    with pytest.raises(AnalyticsError, match="does not exist"):
        restored.wordcloud("missing")


def test_analysis_response_budget_includes_clouds(dataset, themes):
    options = themes.provenance.request.model_copy(deep=True)
    dataset.messages[0].content = "apple orchard harvest fruit apple orchard"
    options.limits.max_response_bytes = 1024
    with pytest.raises(AnalyticsError, match="response budget"):
        execute(
            AnalysisRequest(
                operation="analysis",
                dataset=dataset,
                request=options,
                embedding_batch=batch(prepare(dataset, options)),
            )
        )

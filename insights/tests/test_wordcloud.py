import math
import xml.etree.ElementTree as ET

import orjson
import pytest

from mash.insights.analysis.fit import topics
from mash.insights.analysis.models import AnalysisOptions, AnalysisRequest
from mash.insights.analysis.results import TopicResult
from mash.insights.analysis.selection import prepare
from mash.insights.analysis.worker import execute
from mash.insights.errors import AnalyticsError
from mash.insights.models import Column
from mash.insights.result import QueryResult


@pytest.fixture
def themes(snapshot):
    snapshot.messages[0].content = "apple orchard harvest fruit apple orchard"
    options = AnalysisOptions(action="topics", topic_count=1, seed=42)
    return topics(prepare(snapshot, options), options)


def test_shared_native_spec_retains_measured_terms_and_source_evidence(themes):
    topic = themes.topics[0]
    cloud = themes.wordcloud(topic.id)
    spec = cloud.to_dict()
    shared = themes.charts[f"wordcloud:{topic.id}"]
    assert shared.vega == spec == cloud.to_dict()
    assert shared.vega_lite is None
    assert spec["$schema"].endswith("vega/v5.json")
    data = spec["data"][0]
    assert data["values"] == [
        {
            "term": term.term,
            "weight": term.weight,
            "topic_id": topic.id,
            "__mash_row": index,
        }
        for index, term in enumerate(topic.terms)
    ]
    assert data["transform"][0]["type"] == "wordcloud"
    assert data["transform"][0]["rotate"] == 0
    assert data["transform"][0]["fontSize"] == {"field": "weight"}
    assert data["transform"][0]["fontSizeRange"][0] == 12
    assert spec["usermeta"]["mash.insights"] == themes.provenance.model_dump(
        mode="json"
    )
    assert themes.members(topic.id).members[0].ref.source_id == "laptop"
    assert (
        cloud.result.chart(
            kind="wordcloud", x="term", y="weight", color="topic_id", title=topic.label
        ).to_dict()
        == spec
    )


def test_native_exports_render_real_svg_png_and_offline_html(themes, tmp_path):
    cloud = themes.wordcloud(themes.topics[0].id)
    svg = cloud.to_svg()
    text = [
        element.text
        for element in ET.fromstring(svg).iter()
        if element.tag.endswith("}text")
    ]
    assert "apple" in text
    assert cloud.to_png().startswith(b"\x89PNG\r\n\x1a\n")
    html = cloud.to_html()
    assert "<script src=" not in html
    assert "vega/v5.json" in html
    for extension in ("svg", "png", "html"):
        destination = tmp_path / f"cloud.{extension}"
        cloud.save(destination)
        assert destination.stat().st_size > 100


def test_old_result_can_use_other_views_and_requests_rerun_for_cloud(themes):
    payload = themes.model_dump(mode="json")
    payload["topics"][0].pop("terms")
    payload["charts"] = {}
    restored = TopicResult.model_validate_json(orjson.dumps(payload))
    assert restored.table().rows
    assert restored.timeline().rows
    with pytest.raises(AnalyticsError, match="Rerun this analysis"):
        restored.wordcloud(restored.topics[0].id)
    with pytest.raises(AnalyticsError, match="does not exist"):
        restored.wordcloud("missing")
    query = restored.table().model_dump(mode="json")
    query.pop("vega")
    assert QueryResult.model_validate_json(orjson.dumps(query)).vega is None


@pytest.mark.parametrize("weight", [0, -1, math.nan, math.inf, True, "large", None])
def test_generic_cloud_rejects_invalid_weights(themes, weight):
    result = themes.wordcloud(themes.topics[0].id).result
    result.rows[0][1] = weight
    with pytest.raises(AnalyticsError, match="positive finite"):
        result.chart(kind="wordcloud", x="term", y="weight")


def test_generic_cloud_bounds_and_escaping(themes):
    result = themes.wordcloud(themes.topics[0].id).result
    result.rows = [["</script><img src=x>", 0.3, "topic-0"]]
    result.columns[0] = Column(name="term.label[0]", type="VARCHAR")
    cloud = result.chart(kind="wordcloud", x="term.label[0]", y="weight")
    spec = cloud.to_dict()
    assert spec["data"][0]["transform"][0]["text"] == {"field": r"term\.label\[0\]"}
    assert "</script><img" not in cloud.to_html()
    assert "&lt;/script&gt;&lt;img" in cloud.to_svg()
    result.rows *= 26
    with pytest.raises(AnalyticsError, match="at most 25"):
        result.chart(kind="wordcloud", x="term.label[0]", y="weight")


def test_optional_native_spec_obeys_byte_budget(themes):
    result = themes.wordcloud(themes.topics[0].id).result
    plain = result.model_copy(update={"vega": None})
    maximum = len(orjson.dumps({"ok": True, "result": plain.model_dump(mode="json")}))
    result.enforce_byte_limit(maximum)
    assert result.vega is None
    assert result.vega_lite is None
    assert result.rows == plain.rows
    assert not result.truncated


def test_analysis_response_budget_includes_clouds(snapshot, themes):
    options = themes.provenance.request.model_copy(deep=True)
    snapshot.messages[0].content = "apple orchard harvest fruit apple orchard"
    options.limits.max_response_bytes = 1024
    with pytest.raises(AnalyticsError, match="response budget"):
        execute(
            AnalysisRequest(operation="analysis", snapshot=snapshot, request=options)
        )

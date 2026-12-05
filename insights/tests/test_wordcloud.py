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
from mash.insights.render import render_chart
from mash.insights.result import QueryResult

PHRASES = [
    "database migrations",
    "authentication flow",
    "integration tests",
    "search indexing",
    "release automation",
    "dashboard filters",
    "query performance",
    "schema validation",
    "browser rendering",
    "error handling",
    "source provenance",
    "shared projection",
    "response limits",
    "keyboard navigation",
    "mobile layout",
    "theme selection",
    "message history",
    "saved reports",
    "cluster regions",
    "token colors",
    "api client",
    "test data",
    "build logs",
    "bug fix",
    "setup",
]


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
    layout = next(entry for entry in spec["data"] if entry["name"] == "cloud")
    assert layout["transform"][0]["type"] == "wordcloud"
    assert layout["transform"][0]["rotate"] == 0
    assert layout["transform"][0]["fontSize"] == {
        "expr": "scale('cloudSize', datum.__mash_value)"
    }
    assert {"name": "cloudWeightField", "value": "weight"} in spec["signals"]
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


@pytest.mark.parametrize("width", [288, 358, 640])
def test_phrase_exports_retain_every_term_and_weight_order(themes, width):
    result = themes.wordcloud(themes.topics[0].id).result
    result.rows = [
        [term, (25 - index) / 25, "topic-0"] for index, term in enumerate(PHRASES)
    ]
    spec = result.chart(kind="wordcloud", x="term", y="weight").to_dict()
    spec["width"] = width
    svg = render_chart(spec, grammar="vega", format="svg")
    root = ET.fromstring(svg)
    words = next(
        element for element in root.iter() if "cloud_words" in element.get("class", "")
    )
    assert [element.text for element in words] == PHRASES
    sizes = [float(element.attrib["font-size"].removesuffix("px")) for element in words]
    assert sizes == sorted(sizes, reverse=True)
    assert min(sizes) >= 10
    assert b"Cloud could not fit" not in svg


def test_packing_failure_is_disclosed_and_preserves_every_weighted_row(themes):
    result = themes.wordcloud(themes.topics[0].id).result
    texts = [term + " extended description" * 12 for term in PHRASES]
    result.rows = [
        [term, (25 - index) / 25, "topic-0"] for index, term in enumerate(texts)
    ]
    cloud = result.chart(kind="wordcloud", x="term", y="weight")
    svg = cloud.to_svg()
    assert "Cloud could not fit every term." in svg
    assert "long labels shortened" in svg
    root = ET.fromstring(svg)
    fallback = next(
        element
        for element in root.iter()
        if "fallback_words" in element.get("class", "")
    )
    assert len(fallback) == 25
    assert [
        element.attrib["aria-label"].split(", association")[0] for element in fallback
    ] == texts
    sizes = [
        float(element.attrib["font-size"].removesuffix("px")) for element in fallback
    ]
    assert sizes == sorted(sizes, reverse=True)
    assert cloud.to_png().startswith(b"\x89PNG\r\n\x1a\n")
    assert "Cloud could not fit every term." in cloud.to_html()


def test_compact_cloud_exports_keep_six_similarly_weighted_terms(themes):
    result = themes.wordcloud(themes.topics[0].id).result
    terms = ["tests", "reliability", "fixtures", "assertions", "coverage", "regression"]
    result.rows = [
        [term, (12 - index) ** 1.4 / 300, "topic-0"] for index, term in enumerate(terms)
    ]
    spec = result.chart(kind="wordcloud", x="term", y="weight").to_dict()
    spec["width"] = 163
    next(signal for signal in spec["signals"] if signal["name"] == "cloudHeight")[
        "value"
    ] = 108
    root = ET.fromstring(render_chart(spec, grammar="vega", format="svg"))
    words = next(node for node in root.iter() if "cloud_words" in node.get("class", ""))
    assert [node.text for node in words] == terms
    sizes = [float(node.attrib["font-size"].removesuffix("px")) for node in words]
    assert sizes == sorted(sizes, reverse=True)
    assert min(sizes) >= 10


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
    assert {"name": "cloudTextField", "value": "term.label[0]"} in spec["signals"]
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

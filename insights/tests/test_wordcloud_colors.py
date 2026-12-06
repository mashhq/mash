"""Word colors are validated presentation, retained across exports and refresh."""

import xml.etree.ElementTree as ET

import pytest
from pydantic import ValidationError
from test_wordcloud import themes as themes

from mash import insights
from mash.insights.reports import Definition, ReportStore, refresh_report
from mash.insights.wordcloud import COLORS


@pytest.mark.parametrize(
    "color",
    ["red", "#fff", "#12345678", "#gg0011", "#123456\n", " #123456", "url(x)"],
)
def test_word_color_rejects_non_hex_values(color):
    with pytest.raises(ValidationError):
        insights.WordColor(term="apple", color=color)


def test_word_color_bounds_exact_terms_and_legacy_defaults():
    assert insights.AnalysisPresentation.model_validate({}).word_colors == []
    assert insights.AnalysisPresentation().wordcloud_color_mode == "single"
    valid = insights.WordColor(term="🍎" * 200, color="#aB12Ef")
    assert valid.color == "#aB12Ef"
    for term in ("", " \n", "🍎" * 201):
        with pytest.raises(ValidationError):
            insights.WordColor(term=term, color="#123456")
    override = insights.WordColor(term="apple", color="#123456")
    with pytest.raises(ValidationError, match="unique"):
        insights.AnalysisPresentation(word_colors=[override, override])
    with pytest.raises(ValidationError):
        insights.AnalysisPresentation(
            word_colors=[
                insights.WordColor(term=str(index), color="#123456")
                for index in range(101)
            ]
        )
    assert (
        len(
            insights.AnalysisPresentation(
                word_colors=[
                    override,
                    insights.WordColor(term="Apple", color="#ABCDEF"),
                ]
            ).word_colors
        )
        == 2
    )


@pytest.mark.parametrize("mode", ["single", "multicolor"])
def test_colors_override_accent_and_preserve_measurements(themes, mode):
    topic = themes.topics[0]
    first = topic.terms[0].term
    presentation = insights.AnalysisPresentation(
        wordcloud_color_mode=mode,
        word_colors=[insights.WordColor(term=first, color="#aB12Ef")],
    )
    styled = themes.with_presentation(presentation)
    cloud = styled.wordcloud(topic.id)
    specification = cloud.to_dict()
    values = specification["data"][0]["values"]
    assert values[0]["__mash_color"] == "#aB12Ef"
    for index, value in enumerate(values[1:], 1):
        if mode == "multicolor":
            assert value["__mash_color"] == COLORS[index % len(COLORS)]
        else:
            assert "__mash_color" not in value
    fill = specification["marks"][0]["encode"]["update"]["fill"]["signal"]
    assert fill.startswith("datum.__mash_color || cloudColor ||")
    assert specification["usermeta"]["mash.insights"]["presentation"] == (
        presentation.model_dump(mode="json")
    )
    assert styled.model_dump(exclude={"charts"}) == themes.model_dump(
        exclude={"charts"}
    )
    assert cloud.result.rows == themes.wordcloud(topic.id).result.rows
    svg = ET.fromstring(cloud.to_svg())
    word = next(element for element in svg.iter() if element.text == first)
    assert word.attrib["fill"].lower() == "#ab12ef"


def test_style_inherits_after_roundtrip_and_explicit_defaults_reset(themes):
    topic = themes.topics[0]
    presentation = insights.AnalysisPresentation(wordcloud_color_mode="multicolor")
    styled = themes.with_presentation(presentation)
    restored = insights.TopicResult.model_validate_json(styled.model_dump_json())
    inherited = restored.wordcloud(topic.id).to_dict()["data"][0]["values"]
    assert all("__mash_color" in value for value in inherited)
    for table in (restored.table(), restored.timeline()):
        assert table.provenance.model_dump()["presentation"] == (
            presentation.model_dump()
        )
    reset = restored.wordcloud(
        topic.id, presentation=insights.AnalysisPresentation()
    ).to_dict()["data"][0]["values"]
    assert all("__mash_color" not in value for value in reset)
    reset_result = restored.with_presentation(insights.AnalysisPresentation())
    assert all(
        "__mash_color" not in value
        for value in reset_result.wordcloud(topic.id).to_dict()["data"][0]["values"]
    )


def test_exact_case_matching_and_generic_color_columns(themes, result_fixture):
    topic = themes.topics[0]
    presentation = insights.AnalysisPresentation(
        word_colors=[
            insights.WordColor(term=topic.terms[0].term.upper(), color="#123456")
        ]
    )
    values = themes.wordcloud(topic.id, presentation=presentation).to_dict()["data"][0][
        "values"
    ]
    assert all("__mash_color" not in value for value in values)
    query = result_fixture(
        [("term", "VARCHAR"), ("weight", "BIGINT"), ("category", "VARCHAR")],
        [["apple", 2, "fruit"]],
    )
    generic = query.chart(kind="wordcloud", x="term", y="weight", color="category")
    specification = generic.to_dict()
    theme_scale = next(
        scale for scale in specification["scales"] if scale["name"] == "theme"
    )
    assert theme_scale["domain"] == {
        "data": "words",
        "field": "category",
    }
    assert "__mash_color" not in specification["data"][0]["values"][0]
    query.columns[2].name = "__mash_color"
    with pytest.raises(insights.AnalyticsError, match="presentation fields"):
        query.chart(kind="wordcloud", x="term", y="weight")


@pytest.mark.parametrize("field", ["category.name[0]", r"category\name"])
def test_literal_color_fields_survive_native_rendering(themes, field):
    from mash.insights.models import Column

    result = themes.wordcloud(themes.topics[0].id).result
    result.columns[2] = Column(name=field, type="VARCHAR")
    result.rows = [["apple", 2.0, "fruit"], ["database", 1.0, "software"]]
    cloud = result.chart(kind="wordcloud", x="term", y="weight", color=field)
    svg = ET.fromstring(cloud.to_svg())
    words = {
        element.text: element.attrib.get("fill")
        for element in svg.iter()
        if element.text in {"apple", "database"}
    }
    assert words == {"apple": COLORS[0], "database": COLORS[1]}


def test_saved_refresh_retains_color_presentation(
    themes, dataset, tmp_path, analysis_session
):
    presentation = insights.AnalysisPresentation(
        wordcloud_color_mode="multicolor",
        word_colors=[insights.WordColor(term="apple", color="#CCaAff")],
    )
    store = ReportStore(tmp_path)
    saved = store.save(
        Definition(
            name="Colored themes",
            analysis=themes.provenance.request,
            analysis_presentation=presentation,
        )
    )
    with analysis_session(dataset=dataset) as session:
        refreshed = refresh_report(store, saved, session)
    assert isinstance(refreshed.result, insights.TopicResult)
    assert store.get(saved.id).definition.analysis_presentation == presentation
    values = refreshed.result.wordcloud(themes.topics[0].id).to_dict()["data"][0][
        "values"
    ]
    assert (
        next(value for value in values if value["term"] == "apple")["__mash_color"]
        == "#CCaAff"
    )

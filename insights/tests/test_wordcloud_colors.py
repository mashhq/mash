"""Word colors are validated presentation, retained across results and refresh."""

import pytest
from category_fixture import batch
from pydantic import ValidationError
from test_wordcloud import themes as themes

from mash import insights
from mash.insights.reports import Definition, ReportStore, refresh_report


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
def test_colors_travel_as_presentation_and_preserve_measurements(themes, mode):
    topic = themes.topics[0]
    first = topic.terms[0].term
    presentation = insights.AnalysisPresentation(
        wordcloud_color_mode=mode,
        word_colors=[insights.WordColor(term=first, color="#aB12Ef")],
    )
    styled = themes.with_presentation(presentation)
    cloud = styled.wordcloud(topic.id)
    assert cloud.provenance.model_dump(mode="json")["presentation"] == (
        presentation.model_dump(mode="json")
    )
    assert styled.model_dump(exclude={"charts"}) == themes.model_dump(
        exclude={"charts"}
    )
    assert cloud.rows == themes.wordcloud(topic.id).rows
    assert [column.name for column in cloud.columns] == ["term", "weight", "topic_id"]


def test_style_inherits_after_roundtrip_and_explicit_defaults_reset(themes):
    topic = themes.topics[0]
    presentation = insights.AnalysisPresentation(wordcloud_color_mode="multicolor")
    styled = themes.with_presentation(presentation)
    restored = insights.TopicResult.model_validate_json(styled.model_dump_json())
    for table in (restored.wordcloud(topic.id), restored.table(), restored.timeline()):
        assert table.provenance.model_dump()["presentation"] == (
            presentation.model_dump()
        )
    reset = restored.wordcloud(topic.id, presentation=insights.AnalysisPresentation())
    assert reset.provenance.model_dump()["presentation"] == (
        insights.AnalysisPresentation().model_dump()
    )


def test_saved_refresh_retains_color_presentation(
    themes, dataset, tmp_path, analysis_session, monkeypatch
):
    monkeypatch.setattr(
        "mash.insights.analysis.runtime.embed",
        lambda prepared, **kwargs: batch(prepared),
    )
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
    cloud = refreshed.result.wordcloud(themes.topics[0].id)
    assert cloud.provenance.model_dump(mode="json")["presentation"] == (
        presentation.model_dump(mode="json")
    )

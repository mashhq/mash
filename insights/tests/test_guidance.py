"""Local semantic guidance validates exact inputs and keeps exclusions visible."""

import numpy as np
import pytest
from pydantic import ValidationError
from test_analysis import corpus as corpus
from test_controls import batch, category_controls

from mash import insights
from mash.insights.analysis.fit import clusters, topics
from mash.insights.analysis.models import AnalysisOptions, AnalysisProvenance
from mash.insights.analysis.qualification import signature
from mash.insights.analysis.selection import prepare
from mash.insights.analysis.semantic import category_vectors


def test_multiline_guidance_and_id_controls():
    category = insights.AnalysisCategory(
        id="database",
        name="Databases",
        description="Query planning\nand indexing",
        examples=["A slow SQL query\nneeds a better index"],
    )
    assert "\n" in category.description
    assert insights.SemanticFocus(description="First line\nSecond line").description
    with pytest.raises(ValidationError, match="control characters"):
        insights.AnalysisCategory(
            id="data\x7fbase", name="Database", description="Data"
        )


def test_focus_excluding_every_unit_returns_inspectable_empty_result(corpus):
    controls = insights.AnalysisControls(
        topic_algorithm="bertopic",
        focus=insights.SemanticFocus(description="database", min_similarity=0.99),
    )
    options = AnalysisOptions(action="topics", topic_count=3, controls=controls)
    prepared = prepare(corpus, options)
    vectors = batch(prepared)
    for vector in vectors.vectors[: len(prepared.units)]:
        vector.values = [1.0, 0.0, 0.0]
    result = topics(prepared, options, vectors)
    assert not result.topics and not result.table().rows
    assert result.coverage.analysed_units == 0
    assert len(result.focus_excluded) == 9
    assert all(
        item.member.first_message_id is not None for item in result.focus_excluded
    )
    options = options.model_copy(
        update={
            "action": "clusters",
            "controls": controls.model_copy(update={"categories": []}),
        }
    )
    prepared = prepare(corpus, options)
    vectors = batch(prepared)
    for vector in vectors.vectors[: len(prepared.units)]:
        vector.values = [1.0, 0.0, 0.0]
    grouped = clusters(prepared, options, vectors)
    assert not grouped.clusters and not grouped.membership
    assert grouped.coverage.focus_excluded_units == 9


def test_example_centroids_multilabel_matches_and_zero_centroid(corpus):
    controls = category_controls()
    controls.categories[0].examples = ["database"]
    controls.category_threshold = 0.6
    options = AnalysisOptions(action="topics", controls=controls)
    prepared = prepare(corpus, options)
    result = topics(prepared, options, batch(prepared))
    assert result.topics[0].matched_units == 6
    assert result.topics[1].matched_units == 3
    assert len(result.unclassified) == 3
    assert result.topic_weights["fruit"][3] == pytest.approx(1 / np.sqrt(2))
    with pytest.raises(insights.AnalyticsError, match="zero centroid"):
        category_vectors(
            options,
            {
                "category:fruit:description": np.array([1.0, 0.0]),
                "category:fruit:example:0": np.array([-1.0, 0.0]),
                "category:database:description": np.array([0.0, 1.0]),
            },
        )


def test_label_path_filter_changes_only_display_and_signature_stays(corpus):
    for message in corpus.messages:
        message.content += " /home/james/report.py"
    options = AnalysisOptions(action="topics", controls=category_controls())
    prepared = prepare(corpus, options)
    baseline = topics(prepared, options, batch(prepared))
    filtered_options = options.model_copy(
        update={
            "controls": options.controls.model_copy(
                update={"label_exclude_paths": True}
            )
        }
    )
    filtered = topics(
        prepare(corpus, filtered_options),
        filtered_options,
        batch(prepare(corpus, filtered_options)),
    )
    assert filtered.topic_weights == baseline.topic_weights
    assert [topic.signature for topic in filtered.topics] == [
        topic.signature for topic in baseline.topics
    ]
    assert all(
        "home" not in term.term and "james" not in term.term
        for topic in filtered.topics
        for term in topic.terms
    )
    actual_options = options.model_copy(
        update={"controls": options.controls.model_copy(update={"exclude_paths": True})}
    )
    actual = prepare(corpus, actual_options)
    assert actual.units[0].fingerprint != prepared.units[0].fingerprint


def test_ungrouped_presentation_never_changes_membership(corpus):
    options = AnalysisOptions(action="clusters")
    prepared = prepare(corpus, options)
    result = clusters(prepared, options, batch(prepared))
    hidden = result.with_presentation(
        insights.AnalysisPresentation(show_ungrouped=False)
    )
    assert hidden.membership == result.membership
    assert hidden.ungrouped_count == 9
    assert not hidden.charts["map"].rows
    assert not hidden.charts["summary"].rows
    assert not hidden.charts["map"].truncated
    assert not hidden.map().rows
    assert hidden.map(presentation=insights.AnalysisPresentation()).rows
    provenance = hidden.charts["map"].provenance
    assert isinstance(provenance, AnalysisProvenance)
    assert provenance.presentation.show_ungrouped is False
    assert result.provenance.presentation.show_ungrouped is True
    assert hidden.provenance == result.provenance


def test_chart_exports_retain_display_settings_without_changing_measurements(corpus):
    options = AnalysisOptions(action="topics", controls=category_controls())
    result = topics(prepare(corpus, options), options, batch(prepare(corpus, options)))
    signature = result.topics[0].signature
    assert signature is not None
    presentation = insights.AnalysisPresentation(
        show_excluded=True,
        labels=[insights.DisplayLabel(signature=signature, label="Fruit")],
    )
    displayed = result.with_presentation(presentation)
    for chart in displayed.charts.values():
        encoded = chart.model_dump(mode="json")
        assert encoded["provenance"]["presentation"] == presentation.model_dump()
    assert displayed.provenance == result.provenance
    assert displayed.topic_weights == result.topic_weights
    assert displayed.topics == result.topics
    assert result.provenance.presentation.labels == []


def test_display_signature_ignores_roundtrip_noise_but_tracks_result_changes(corpus):
    options = AnalysisOptions(action="topics", topic_count=3)
    units = prepare(corpus, options).units
    weights = np.full(len(units), 0.2)
    baseline = signature("nmf", units, weights)
    assert signature("nmf", units, weights + 1e-14) == baseline
    assert signature("nmf", units, weights + 0.001) != baseline
    assert signature("lda", units, weights) != baseline
    changed = units.copy()
    changed[0] = units[0].model_copy(
        update={"ref": units[0].ref.model_copy(update={"source_id": "other-source"})}
    )
    assert signature("nmf", changed, weights) != baseline
    assert signature("nmf", units[:-1], weights[:-1]) != baseline
    assert np.array_equal(weights, np.full(len(units), 0.2))

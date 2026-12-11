"""Membership regions retain canonical coordinates and source-linked identities."""

import pytest
from test_analysis import corpus as corpus
from test_analysis import embeddings

from mash import insights
from mash.insights.analysis.fit import clusters
from mash.insights.analysis.models import AnalysisOptions
from mash.insights.analysis.selection import prepare


def grouped(corpus):
    options = AnalysisOptions(action="clusters", group_count=3)
    prepared = prepare(corpus, options)
    return clusters(prepared, options, embeddings(prepared))


def test_group_regions_preserve_coordinates_membership_and_source_rows(corpus):
    result = grouped(corpus)
    plain = result.map(seed=4)
    panels = result.map(seed=4, layout="groups")
    assert panels.rows == plain.rows
    assert panels.provenance == plain.provenance
    assert panels.visualization is not None
    assert panels.visualization.layout == "regions"
    assert plain.visualization is not None
    assert plain.visualization.layout is None
    assert "vega" not in panels.model_dump()
    assert "vega_lite" not in plain.model_dump()
    assert result.charts["groups"].visualization.layout == "regions"
    assert result.charts["groups"].visualization.facet is None


def test_group_panels_bound_sampling_and_keep_ungrouped_evidence(corpus):
    options = AnalysisOptions(action="clusters")
    prepared = prepare(corpus, options)
    result = clusters(prepared, options, embeddings(prepared))
    table = result.map(layout="groups", max_points=2)
    assert table.truncated and len(table.rows) == 2
    assert all(row[2] is None for row in table.rows)
    assert all(row[3] == "Ungrouped" for row in table.rows)
    hidden = result.map(
        layout="groups",
        presentation=insights.AnalysisPresentation(show_ungrouped=False),
    )
    assert hidden.rows == []
    with pytest.raises(insights.AnalyticsError, match="layout"):
        result.map(layout="invalid")  # ty: ignore[invalid-argument-type]


def test_map_colors_keep_group_identity_with_duplicate_labels(corpus):
    result = grouped(corpus)
    presentation = insights.AnalysisPresentation(
        labels=[
            insights.DisplayLabel(signature=group.signature, label="Same name")
            for group in result.clusters
        ]
    )
    result = result.with_presentation(presentation)
    for layout in ("map", "groups"):
        table = result.charts[layout]
        assert table.visualization is not None
        assert table.visualization.color == "cluster_id"
        assert table.visualization.color_domain == [
            group.id for group in result.clusters
        ]
        assert {row[3] for row in table.rows if row[2] is not None} == {"Same name"}
    result.projection.fitted = False
    result.projection.reason = "insufficient_units"
    assert "Point positions carry no similarity meaning" in result.map().warnings[-1]
    assert "approximate dialogue similarity" not in result.map().warnings[-1]
    sampled = result.map(max_points=1)
    assert sampled.visualization is not None
    assert sampled.visualization.color_domain == [group.id for group in result.clusters]


def test_fresh_sdk_map_default_preserves_explicit_legacy_controls(
    corpus, monkeypatch, analysis_session
):
    expected = grouped(corpus)
    captured = []

    def analyse(options, cancel_event):
        captured.append(options)
        return expected

    with analysis_session(dataset=corpus) as session:
        monkeypatch.setattr(session, "_analyse", analyse)
        session.clusters()
        session.clusters(group_count=3)
        session.clusters(controls=insights.AnalysisControls())
        session.clusters(
            controls=insights.AnalysisControls(cluster_algorithm="semantic")
        )
    assert [options.controls.cluster_algorithm for options in captured] == [
        "auto",
        "auto",
        "auto",
        "semantic",
    ]
    assert [options.controls.projection for options in captured] == [
        "umap",
        "umap",
        "pca",
        "pca",
    ]


def test_hidden_ungrouped_keeps_every_grouped_row_and_coordinate(corpus):
    result = grouped(corpus)
    result.membership[-1].cluster_id = None
    result.ungrouped_count = 1
    shown = result.map(layout="groups", max_points=8)
    presentation = insights.AnalysisPresentation(
        show_ungrouped=False,
        labels=[
            insights.DisplayLabel(signature=group.signature, label="Same name")
            for group in result.clusters
        ],
    )
    hidden = result.map(layout="groups", max_points=8, presentation=presentation)
    grouped_rows = {
        tuple(row[4:7]): row[:3] for row in shown.rows if row[2] is not None
    }
    assert {tuple(row[4:7]): row[:3] for row in hidden.rows} == grouped_rows

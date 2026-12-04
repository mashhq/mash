"""Group panels retain measured coordinates and source-linked point identities."""

import re
from xml.etree import ElementTree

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


def test_group_panels_preserve_coordinates_membership_and_source_rows(corpus):
    result = grouped(corpus)
    plain = result.map(seed=4)
    panels = result.map(seed=4, layout="groups")
    assert panels.rows == plain.rows
    spec = panels.vega_lite
    assert spec is not None
    assert plain.vega_lite is not None
    assert spec["facet"]["field"] == "cluster_id"
    assert spec["spec"]["mark"]["type"] == "point"
    assert spec["resolve"]["scale"] == {"x": "shared", "y": "shared"}
    assert spec["columns"] == 2
    assert spec["spec"]["encoding"]["x"]["scale"]["zero"] is False
    assert spec["spec"]["encoding"]["y"]["scale"]["zero"] is False
    assert (
        spec["usermeta"]["mash.insights"]
        == plain.vega_lite["usermeta"]["mash.insights"]
    )
    for index, row in enumerate(spec["data"]["values"]):
        assert row["__mash_row"] == index
        assert row["chat_id"] == panels.rows[index][5]
        assert (row["x"], row["y"]) == tuple(panels.rows[index][:2])
    assert result.charts["groups"].visualization.facet == "cluster_id"


def test_group_headers_exports_and_duplicate_display_labels(corpus, tmp_path):
    result = grouped(corpus)
    display = insights.AnalysisPresentation(
        labels=[
            insights.DisplayLabel(signature=group.signature, label="Same name")
            for group in result.clusters
        ]
    )
    table = result.map(layout="groups", presentation=display)
    chart = table.chart(kind="scatter", x="x", y="y", color="cluster_id")
    spec = chart.to_dict()
    assert spec["facet"]["field"] == "cluster_id"
    assert spec["spec"]["encoding"]["color"]["scale"]["domain"] == [
        group.id for group in result.clusters
    ]
    svg = chart.to_svg()
    labels = [node.text for node in ElementTree.fromstring(svg).iter()]
    assert labels.count("Same name") == 3
    assert svg.count('aria-label="x:') == 9
    for suffix in ("png", "svg", "html"):
        path = tmp_path / f"groups.{suffix}"
        chart.save(path)
        assert path.stat().st_size > 100
    assert "<script src=" not in (tmp_path / "groups.html").read_text()


def test_rendered_group_panels_preserve_relative_spread(corpus):
    result = grouped(corpus)
    table = result.map(layout="groups")
    table.rows = [row.copy() for row in table.rows[:4]]
    for row, coordinate, group in zip(
        table.rows,
        (0.0, 1.0, 10.0, 20.0),
        (result.clusters[0],) * 2 + (result.clusters[1],) * 2,
        strict=True,
    ):
        row[:4] = [coordinate, coordinate, group.id, group.label]
    chart = table.chart(kind="scatter", x="x", y="y", color="cluster_id")
    positions = {}
    for node in ElementTree.fromstring(chart.to_svg()).iter():
        label = node.get("aria-label", "")
        if not label.startswith("x:"):
            continue
        coordinate = float(label.split(";", 1)[0].removeprefix("x:"))
        transform = re.fullmatch(
            r"translate\(([^,]+),([^\)]+)\)", node.attrib["transform"]
        )
        assert transform is not None
        positions[coordinate] = tuple(float(value) for value in transform.groups())
    assert len(positions) == 4
    for dimension in (0, 1):
        compact_span = abs(positions[1.0][dimension] - positions[0.0][dimension])
        broad_span = abs(positions[20.0][dimension] - positions[10.0][dimension])
        assert compact_span / broad_span == pytest.approx(0.1)


def test_group_panels_bound_sampling_and_keep_ungrouped_evidence(corpus):
    options = AnalysisOptions(action="clusters")
    prepared = prepare(corpus, options)
    result = clusters(prepared, options, embeddings(prepared))
    table = result.map(layout="groups", max_points=2)
    assert table.truncated and len(table.rows) == 2
    assert all(row[2] is None for row in table.rows)
    spec = table.vega_lite
    assert spec is not None
    assert spec["spec"]["encoding"]["color"]["condition"]["value"] == "#79766f"
    assert (
        "Ungrouped"
        in table.chart(kind="scatter", x="x", y="y", color="cluster_id").to_svg()
    )
    hidden = result.map(
        layout="groups",
        presentation=insights.AnalysisPresentation(show_ungrouped=False),
    )
    assert hidden.rows == []
    with pytest.raises(insights.AnalyticsError, match="layout"):
        result.map(layout="invalid")  # ty: ignore[invalid-argument-type]


def test_generic_facet_column_and_panel_bounds(snapshot):
    with insights.connect(snapshot=snapshot) as session:
        result = session.sql("SELECT range AS x, range AS y FROM range(52)")
    with pytest.raises(insights.AnalyticsError, match="51 panels"):
        result.chart(kind="scatter", x="x", y="y", facet="x")
    with pytest.raises(insights.AnalyticsError, match="scatter"):
        result.chart(kind="bar", x="x", y="y", facet="x")
    with pytest.raises(insights.AnalyticsError, match="columns"):
        result.chart(kind="scatter", x="x", y="y", facet="missing")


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
    result.projection.fitted = False
    result.projection.reason = "insufficient_units"
    assert "Point positions carry no similarity meaning" in result.map().warnings[-1]
    assert "approximate dialogue similarity" not in result.map().warnings[-1]
    sampled = result.map(max_points=1)
    spec = sampled.vega_lite
    assert spec is not None
    color = spec["encoding"]["color"]
    assert color["legend"]["values"] == [sampled.rows[0][2]]
    assert color["scale"]["domain"] == [group.id for group in result.clusters]


def test_fresh_sdk_map_default_preserves_explicit_legacy_controls(corpus, monkeypatch):
    expected = grouped(corpus)
    captured = []

    def analyse(options, cancel_event):
        captured.append(options)
        return expected

    with insights.connect(snapshot=corpus) as session:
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

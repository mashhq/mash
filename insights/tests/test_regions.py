"""Bounded native membership layouts and portable SDK exports."""

import math
import re
from importlib.resources import files
from xml.etree import ElementTree

import orjson
import pytest
from test_cluster_charts import point_positions

from mash import insights
from mash.insights.chart import Chart
from mash.insights.models import ChartSpec


def region_table(snapshot, count, groups):
    with insights.connect(snapshot=snapshot) as session:
        result = session.sql(
            "SELECT range::DOUBLE AS horizontal, "
            "sin(range)::DOUBLE AS vertical, "
            "(range % $groups)::VARCHAR AS category FROM range($count)",
            params={"groups": groups, "count": count},
            limits=insights.Limits(max_rows=max(1, count)),
        )
    result.visualization = ChartSpec(
        type="scatter", x="horizontal", y="vertical", color="category", layout="regions"
    )
    return result


@pytest.mark.parametrize(
    "count,groups", [(0, 1), (1, 1), (2, 2), (2000, 50), (10000, 50)]
)
def test_native_regions_bound_every_actual_point(snapshot, count, groups):
    result = region_table(snapshot, count, groups)
    chart = result.chart(kind="scatter", x="horizontal", y="vertical", color="category")
    spec = chart.to_dict()
    assert spec["usermeta"]["mash.x"] == "horizontal"
    assert spec["usermeta"]["mash.y"] == "vertical"
    assert spec["usermeta"]["mash.color"] == "category"
    assert spec["usermeta"]["mash.layout"] == "cluster-regions-v1"
    svg = chart.to_svg()
    positions = point_positions(svg)
    assert len(positions) == count
    assert 'aria-label="Grouped items"' in svg
    assert 'aria-label="Ungrouped items"' in svg
    if count:
        assert 'aria-label="Item 0, ' in svg
    assert all(
        math.isfinite(x) and math.isfinite(y) and 0 <= x <= 720 and 0 <= y <= 540
        for x, y in positions.values()
    )
    assert result.rows == [
        [row["horizontal"], row["vertical"], row["category"]]
        for row in spec["data"][0]["values"]
    ]


def test_ungrouped_and_identical_points_remain_visible(snapshot):
    result = region_table(snapshot, 2000, 1)
    result.rows = [[0.0, 0.0, None] for _ in result.rows]
    chart = Chart(result, result.visualization)
    svg = chart.to_svg()
    positions = point_positions(svg)
    assert 'aria-label="Item 0, Ungrouped"' in svg
    assert len(positions) == 2000
    assert len(set(positions.values())) == 2000
    assert all(0 <= x <= 720 and 0 <= y <= 540 for x, y in positions.values())
    result.rows = [[0.0, 0.0, "same"] for _ in result.rows]
    positions = point_positions(Chart(result, result.visualization).to_svg())
    assert len(set(positions.values())) == 2000


def test_groups_are_separated_and_same_source_ids_survive(snapshot):
    result = region_table(snapshot, 52, 6)
    svg = Chart(result, result.visualization).to_svg()
    positions = point_positions(svg)
    boxes = []
    for group in range(6):
        points = [
            positions[index]
            for index, row in enumerate(result.rows)
            if row[2] == str(group)
        ]
        boxes.append(
            (
                min(x for x, _ in points),
                max(x for x, _ in points),
                min(y for _, y in points),
                max(y for _, y in points),
            )
        )
    # Separate packed group circles imply every point belongs to one compact region.
    for index, left in enumerate(boxes):
        for right in boxes[index + 1 :]:
            assert (
                left[1] < right[0]
                or right[1] < left[0]
                or left[3] < right[2]
                or right[3] < left[2]
            )
    root = ElementTree.fromstring(svg)
    marks = [node for node in root.iter() if "chat_points" in node.get("class", "")]
    assert len(marks) == 1
    assert len(list(marks[0])) == 52


def test_region_limits_and_explicit_facet_compatibility(snapshot):
    result = region_table(snapshot, 52, 52)
    with pytest.raises(insights.AnalyticsError, match="51 groups"):
        Chart(result, result.visualization)
    result.rows = [[float(index), 0.0, index] for index in range(50)]
    result.rows.extend([[0.0, 0.0, True], [0.0, 0.0, 1.0]])
    with pytest.raises(insights.AnalyticsError, match="51 groups"):
        Chart(result, result.visualization)
    result = region_table(snapshot, 2, 2)
    with pytest.raises(insights.AnalyticsError, match="no facet"):
        result.chart(
            kind="scatter",
            x="horizontal",
            y="vertical",
            color="category",
            facet="category",
            layout="regions",
        )
    facet = result.chart(
        kind="scatter", x="horizontal", y="vertical", color="category", facet="category"
    )
    assert facet.to_dict()["facet"]["field"] == "category"
    bar = result.chart(kind="bar", x="category", y="vertical", color="category")
    assert bar.specification.layout is None
    scatter = result.chart(kind="scatter", x="horizontal", y="vertical")
    assert scatter.specification.layout is None
    result.rows[0][0] = None
    with pytest.raises(insights.AnalyticsError, match="finite"):
        result.chart(
            kind="scatter",
            x="horizontal",
            y="vertical",
            color="category",
            layout="regions",
        )


def test_region_template_is_packaged_and_exports_share_grammar(snapshot, tmp_path):
    template = orjson.loads(
        files("mash.insights").joinpath("cluster_regions.json").read_bytes()
    )
    assert template["usermeta"]["mash.layout"] == "cluster-regions-v1"
    result = region_table(snapshot, 10, 2)
    result.attach_chart()
    assert result.vega_lite is None and result.vega is not None
    chart = Chart(result, result.visualization)
    for suffix in ("svg", "png", "html"):
        target = tmp_path / f"regions.{suffix}"
        chart.save(target)
        assert target.stat().st_size > 100
    assert re.search(r"<script\s+src=", (tmp_path / "regions.html").read_text()) is None

from datetime import date, timedelta
from xml.etree import ElementTree

import pytest
from vl_convert import vl_convert

from mash.insights import AnalyticsError


def test_chart_exports_and_notebook(result_fixture, tmp_path):
    result = result_fixture(
        [("agent", "VARCHAR"), ("n", "BIGINT")], [["codex", 1], ["claude-code", 1]]
    )
    chart = result.chart(kind="bar", x="agent", y="n", title="Agent activity")
    assert (
        chart.to_dict()["usermeta"]["mash.insights"]["source_revision"] == "fixture-v1"
    )
    for extension in ("svg", "png", "html"):
        path = tmp_path / f"chart.{extension}"
        chart.save(path)
        assert path.stat().st_size > 100
    assert "<svg" in chart._repr_mimebundle_()["image/svg+xml"]
    assert (tmp_path / "chart.png").read_bytes().startswith(b"\x89PNG")
    assert b"fixture-v1" in (tmp_path / "chart.png").read_bytes()
    assert "fixture-v1" in (tmp_path / "chart.svg").read_text()
    assert "<script src=" not in (tmp_path / "chart.html").read_text()
    result.save_csv(tmp_path / "data.csv")
    assert "agent,n" in (tmp_path / "data.csv").read_text()
    assert len(result.to_pandas()) == 2


def test_chart_rejects_bad_columns(result_fixture):
    result = result_fixture(
        [("agent", "VARCHAR"), ("n", "BIGINT")], [["codex", 1], ["claude-code", 1]]
    )
    with pytest.raises(AnalyticsError):
        result.chart(kind="bar", x="missing", y="n")
    with pytest.raises(AnalyticsError):
        result.chart(kind="line", x="n", y="agent")


def test_untrusted_labels_are_escaped(result_fixture):
    result = result_fixture(
        [("category", "VARCHAR"), ("n", "INTEGER")],
        [["</script><img src=x onerror=alert(1)>", 1]],
    )
    chart = result.chart(kind="bar", x="category", y="n")
    assert "<img src=x" not in chart.to_svg()
    assert "</script><img" not in chart.to_html()


@pytest.mark.parametrize(
    "kind", ["bar", "line", "scatter", "heatmap", "stacked_bar", "stacked_area"]
)
def test_all_supported_charts_render(result_fixture, kind):
    result = result_fixture(
        [("x", "BIGINT"), ("y", "BIGINT"), ("series", "BIGINT")],
        [[index, index + 1, index % 2] for index in range(4)],
    )
    chart = result.chart(kind=kind, x="x", y="y", color="series")
    assert "<svg" in chart.to_svg()


def test_grouped_bars_use_distinct_offsets(result_fixture):
    result = result_fixture(
        [("project", "VARCHAR"), ("agent", "VARCHAR"), ("chats", "INTEGER")],
        [["mash", "Codex", 4]],
    )
    chart = result.chart(kind="bar", x="project", y="chats", color="agent")
    assert chart.to_dict()["encoding"]["xOffset"] == {"field": "agent"}
    single = result.chart(kind="bar", x="agent", y="chats", color="agent").to_dict()
    assert "xOffset" not in single["encoding"]
    assert single["encoding"]["color"]["legend"] is None


def test_nominal_axes_preserve_query_order(result_fixture):
    result = result_fixture(
        [("month", "VARCHAR"), ("day", "VARCHAR"), ("n", "INTEGER")],
        [["Sep", "Tuesday", 3], ["Oct", "Monday", 4], ["Nov", "Friday", 5]],
    )
    chart = result.chart(kind="heatmap", x="month", y="day", color="n").to_dict()
    assert chart["encoding"]["x"]["sort"] is None
    assert chart["encoding"]["x"]["axis"] == {
        "labelAngle": 0,
        "labelOverlap": "greedy",
        "labelLimit": 160,
    }
    assert chart["encoding"]["y"]["sort"] is None
    assert "sort" not in chart["encoding"]["color"]
    assert [row["month"] for row in chart["data"]["values"]] == ["Sep", "Oct", "Nov"]


@pytest.mark.parametrize("kind", ["bar", "stacked_bar"])
@pytest.mark.parametrize("sql_type", ["DATE", "TIMESTAMP", "TIMESTAMPTZ"])
def test_temporal_bars_label_each_actual_week(result_fixture, kind, sql_type):
    suffix = {"DATE": "", "TIMESTAMP": "T00:00:00", "TIMESTAMPTZ": "T00:00:00+00:00"}
    result = result_fixture(
        [("week", sql_type), ("agent", "VARCHAR"), ("n", "BIGINT")],
        [
            [
                (date(2026, 9, 7) + timedelta(weeks=index)).isoformat()
                + suffix[sql_type],
                "Codex",
                index + 1,
            ]
            for index in range(12)
        ],
    )
    chart = result.chart(kind=kind, x="week", y="n", color="agent")
    spec = chart.to_dict()
    assert spec["encoding"]["x"]["type"] == "ordinal"
    assert spec["encoding"]["x"]["sort"] is None
    assert [row["week"] for row in spec["data"]["values"]] == [
        row[0] for row in result.rows
    ]
    compiled = vl_convert.vegalite_to_vega(spec)
    assert (
        next(scale for scale in compiled["scales"] if scale["name"] == "x")["type"]
        == "band"
    )
    root = ElementTree.fromstring(chart.to_svg())
    labels = [
        list(node.itertext()) for node in root.iter("{http://www.w3.org/2000/svg}text")
    ]
    for row in result.rows:
        assert isinstance(row[0], str)
        assert [row[0][5:10], "2026"] in labels


def test_temporal_bar_groups_preserve_years_nulls_and_query_order(result_fixture):
    result = result_fixture(
        [("day", "DATE"), ("n", "INTEGER")],
        [["2027-01-04", 1], [None, 2], ["2026-01-04", 3]],
    )
    chart = result.chart(kind="bar", x="day", y="n")
    assert [row["day"] for row in chart.to_dict()["data"]["values"]] == [
        "2027-01-04",
        None,
        "2026-01-04",
    ]
    root = ElementTree.fromstring(chart.to_svg())
    labels = [
        list(node.itertext()) for node in root.iter("{http://www.w3.org/2000/svg}text")
    ]
    assert ["01-04", "2027"] in labels
    assert ["01-04", "2026"] in labels
    assert ["Missing"] in labels
    assert labels.index(["01-04", "2027"]) < labels.index(["Missing"])
    assert labels.index(["Missing"]) < labels.index(["01-04", "2026"])


@pytest.mark.parametrize("color", [None, "instant"])
def test_temporal_bar_groups_keep_submillisecond_precision(result_fixture, color):
    result = result_fixture(
        [("instant", "TIMESTAMP"), ("n", "INTEGER")],
        [["2026-09-07T12:34:56.123456", 1], ["2026-09-07T12:34:56.123457", 2]],
    )
    chart = result.chart(kind="bar", x="instant", y="n", color=color)
    assert [row["instant"] for row in chart.to_dict()["data"]["values"]] == [
        row[0] for row in result.rows
    ]
    root = ElementTree.fromstring(chart.to_svg())
    marks = [
        node.attrib["aria-label"]
        for node in root.iter()
        if node.attrib.get("role") == "graphics-symbol"
        and "instant:" in node.attrib.get("aria-label", "")
    ]
    assert len(marks) == 2
    assert any("12:34:56.123456" in label for label in marks)
    assert any("12:34:56.123457" in label for label in marks)


def test_temporal_line_uses_true_utc_time_spacing(result_fixture):
    result = result_fixture(
        [("day", "DATE"), ("n", "INTEGER")],
        [["2026-09-07", 1], ["2026-09-08", 2], ["2026-10-01", 3]],
    )
    spec = result.chart(kind="line", x="day", y="n").to_dict()
    assert spec["encoding"]["x"]["type"] == "temporal"
    assert spec["encoding"]["x"]["scale"] == {"type": "utc"}
    compiled = vl_convert.vegalite_to_vega(spec)
    assert (
        next(scale for scale in compiled["scales"] if scale["name"] == "x")["type"]
        == "utc"
    )
    assert "point" not in spec["mark"]


@pytest.mark.parametrize(
    ("x", "sql_type"),
    [("2026-12-03", "VARCHAR"), ("2026-12-03", "DATE"), (3, "INTEGER")],
)
def test_single_observation_line_has_visible_point_and_tooltip(
    result_fixture, x, sql_type
):
    result = result_fixture([("day", sql_type), ("prompts", "INTEGER")], [[x, 1]])
    chart = result.chart(kind="line", x="day", y="prompts")
    specification = chart.to_dict()
    assert specification["mark"]["point"]["filled"] is True
    assert specification["data"]["values"][0]["__mash_row"] == 0
    assert specification["usermeta"]["mash.insights"] == result.provenance.model_dump(
        mode="json"
    )
    root = ElementTree.fromstring(chart.to_svg())
    points = [
        node for node in root.iter() if node.get("aria-roledescription") == "point"
    ]
    assert len(points) == 1
    assert points[0].get("d") == "M4,0A4,4,0,1,1,-4,0A4,4,0,1,1,4,0"
    assert "prompts: 1" in points[0].get("aria-label", "")


def test_line_points_only_highlight_singleton_series_with_valid_coordinates(
    result_fixture,
):
    result = result_fixture(
        [("x", "INTEGER"), ("y", "INTEGER"), ("agent", "VARCHAR")],
        [
            [1, 2, "regular"],
            [2, 3, "regular"],
            [1, None, "sparse"],
            [2, 4, "sparse"],
            [None, 5, "sparse"],
            [1, None, "missing"],
        ],
    )
    chart = result.chart(kind="line", x="x", y="y", color="agent")
    assert chart.to_dict()["mark"]["point"]["size"] == {
        "expr": "indexof([3], datum.__mash_row) >= 0 ? 64 : 0"
    }
    root = ElementTree.fromstring(chart.to_svg())
    points = [
        node
        for node in root.iter()
        if node.get("aria-roledescription") == "point" and node.get("d") != "M0,0"
    ]
    assert len(points) == 1
    assert points[0].get("aria-label") == "x: 2; y: 4; agent: sparse"


@pytest.mark.parametrize("rows", [[[1, None]], [[None, 1]]])
def test_missing_line_coordinates_do_not_create_points(result_fixture, rows):
    result = result_fixture([("x", "INTEGER"), ("y", "INTEGER")], rows)
    assert "point" not in result.chart(kind="line", x="x", y="y").to_dict()["mark"]


def test_heatmap_number_and_date_axes_ascend_whatever_the_row_order(result_fixture):
    # Rows ordered by weekday: hour 2 appears before hour 0, and 1 Mon (which
    # has no hour 0) before 2 Tue.
    result = result_fixture(
        [("weekday", "VARCHAR"), ("hour", "INTEGER"), ("n", "BIGINT")],
        [["1 Mon", 2, 5], ["1 Mon", 16, 9], ["2 Tue", 0, 4], ["2 Tue", 2, 1]],
    )
    chart = result.chart(kind="heatmap", x="hour", y="weekday", color="n")
    spec = chart.to_dict()
    assert spec["encoding"]["x"]["sort"] == "ascending"
    # Text keeps the order the query gave it.
    assert spec["encoding"]["y"]["sort"] is None
    axes = " ".join(
        node.attrib.get("aria-label", "")
        for node in ElementTree.fromstring(chart.to_svg()).iter()
    )
    assert "with 3 values: 0, 2, 16" in axes, axes
    assert "with 2 values: 1 Mon, 2 Tue" in axes, axes
    # Combinations without a row (1 Mon at hour 0) show the grid's colour, not
    # the page's near-black background.
    assert spec["config"]["view"]["fill"] == "#38352e"
    assert spec["config"]["background"] != spec["config"]["view"]["fill"]

    dated = result_fixture(
        [("day", "DATE"), ("agent", "VARCHAR"), ("n", "BIGINT")],
        [["2026-11-03", "codex", 1], ["2026-11-01", "claude-code", 2]],
    )
    spec = dated.chart(kind="heatmap", x="day", y="agent", color="n").to_dict()
    assert spec["encoding"]["x"]["sort"] == "ascending"
    # Bars still follow the query's order.
    bars = result.chart(kind="bar", x="hour", y="n").to_dict()
    assert bars["encoding"]["x"].get("sort") != "ascending"

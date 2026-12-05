from xml.etree import ElementTree

import pytest
from vl_convert import vl_convert

from mash.insights import AnalyticsError, connect


def test_chart_exports_and_notebook(snapshot, tmp_path):
    with connect(snapshot=snapshot) as session:
        result = session.sql("SELECT agent, count(*) AS n FROM chats GROUP BY agent")
    chart = result.chart(kind="bar", x="agent", y="n", title="Agent activity")
    assert chart.to_dict()["usermeta"]["mash.insights"]["snapshot_id"] == "fixture-v1"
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


def test_chart_rejects_bad_columns(snapshot):
    with connect(snapshot=snapshot) as session:
        result = session.sql("SELECT agent, count(*) AS n FROM chats GROUP BY agent")
    with pytest.raises(AnalyticsError):
        result.chart(kind="bar", x="missing", y="n")
    with pytest.raises(AnalyticsError):
        result.chart(kind="line", x="n", y="agent")


def test_untrusted_labels_are_escaped(snapshot):
    with connect(snapshot=snapshot) as session:
        result = session.sql(
            "SELECT $label AS category, 1 AS n",
            {"label": "</script><img src=x onerror=alert(1)>"},
        )
    chart = result.chart(kind="bar", x="category", y="n")
    assert "<img src=x" not in chart.to_svg()
    assert "</script><img" not in chart.to_html()


@pytest.mark.parametrize(
    "kind", ["bar", "line", "scatter", "heatmap", "stacked_bar", "stacked_area"]
)
def test_all_supported_charts_render(snapshot, kind):
    with connect(snapshot=snapshot) as session:
        result = session.sql(
            "SELECT range AS x, range + 1 AS y, range % 2 AS series FROM range(4)"
        )
    chart = result.chart(kind=kind, x="x", y="y", color="series")
    assert "<svg" in chart.to_svg()


def test_grouped_bars_use_distinct_offsets(snapshot):
    with connect(snapshot=snapshot) as session:
        result = session.sql("SELECT 'mash' AS project, 'Codex' AS agent, 4 AS chats")
    chart = result.chart(kind="bar", x="project", y="chats", color="agent")
    assert chart.to_dict()["encoding"]["xOffset"] == {"field": "agent"}
    single = result.chart(kind="bar", x="agent", y="chats", color="agent").to_dict()
    assert "xOffset" not in single["encoding"]
    assert single["encoding"]["color"]["legend"] is None


def test_nominal_axes_preserve_query_order(snapshot):
    with connect(snapshot=snapshot) as session:
        result = session.sql(
            "SELECT * FROM (VALUES ('Sep', 'Tuesday', 3), "
            "('Oct', 'Monday', 4), ('Nov', 'Friday', 5)) AS data(month, day, n)"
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
def test_temporal_bars_label_each_actual_week(snapshot, kind, sql_type):
    with connect(snapshot=snapshot) as session:
        result = session.sql(
            f"SELECT CAST(DATE '2026-09-07' + i * INTERVAL '7 days' "
            f"AS {sql_type}) AS week, 'Codex' AS agent, i + 1 AS n "
            "FROM range(12) AS weeks(i) ORDER BY i"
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


def test_temporal_bar_groups_preserve_years_nulls_and_query_order(snapshot):
    with connect(snapshot=snapshot) as session:
        result = session.sql(
            "SELECT * FROM (VALUES (DATE '2027-01-04', 1), "
            "(NULL, 2), (DATE '2026-01-04', 3)) AS data(day, n)"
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
def test_temporal_bar_groups_keep_submillisecond_precision(snapshot, color):
    with connect(snapshot=snapshot) as session:
        result = session.sql(
            "SELECT * FROM (VALUES (TIMESTAMP '2026-09-07 12:34:56.123456', 1), "
            "(TIMESTAMP '2026-09-07 12:34:56.123457', 2)) AS data(instant, n)"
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


def test_temporal_line_uses_true_utc_time_spacing(snapshot):
    with connect(snapshot=snapshot) as session:
        result = session.sql(
            "SELECT * FROM (VALUES (DATE '2026-09-07', 1), "
            "(DATE '2026-09-08', 2), (DATE '2026-10-01', 3)) AS data(day, n)"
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


@pytest.mark.parametrize("x", ["'2026-12-03'", "DATE '2026-12-03'", "3"])
def test_single_observation_line_has_visible_point_and_tooltip(snapshot, x):
    with connect(snapshot=snapshot) as session:
        result = session.sql(f"SELECT {x} AS day, 1 AS prompts")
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


def test_line_points_only_highlight_singleton_series_with_valid_coordinates(snapshot):
    with connect(snapshot=snapshot) as session:
        result = session.sql(
            "SELECT * FROM (VALUES (1, 2, 'regular'), (2, 3, 'regular'), "
            "(1, NULL, 'sparse'), (2, 4, 'sparse'), (NULL, 5, 'sparse'), "
            "(1, NULL, 'missing')) AS data(x, y, agent)"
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


@pytest.mark.parametrize("rows", ["(1, NULL)", "(NULL, 1)"])
def test_missing_line_coordinates_do_not_create_points(snapshot, rows):
    with connect(snapshot=snapshot) as session:
        result = session.sql(f"SELECT * FROM (VALUES {rows}) AS data(x, y)")
    assert "point" not in result.chart(kind="line", x="x", y="y").to_dict()["mark"]

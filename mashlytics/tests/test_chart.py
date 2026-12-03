import pytest

from mashlytics import AnalyticsError, connect


def test_chart_exports_and_notebook(snapshot, tmp_path):
    with connect(snapshot=snapshot) as session:
        result = session.sql("SELECT agent, count(*) AS n FROM chats GROUP BY agent")
    chart = result.chart(kind="bar", x="agent", y="n", title="Agent activity")
    assert chart.to_dict()["usermeta"]["mashlytics"]["snapshot_id"] == "fixture-v1"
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


@pytest.mark.parametrize("kind", ["bar", "line", "scatter", "heatmap", "stacked_bar"])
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

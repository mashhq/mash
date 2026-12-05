"""Count-preserving distributions and explicit chart option boundaries."""

import math
from xml.etree import ElementTree

import pytest
from pydantic import ValidationError
from vl_convert import vl_convert

from mash.insights import AnalyticsError
from mash.insights.__main__ import REQUEST, execute
from mash.insights.models import ChartSpec, Column


def observations(result_fixture, values):
    result = result_fixture(
        [("minutes", "DOUBLE"), ("agent", "VARCHAR")], [[1.0, "codex"]]
    )
    return result.model_copy(update={"rows": values})


def test_histogram_edges_overflow_nulls_and_per_group_shares(result_fixture):
    result = observations(
        result_fixture,
        [
            [-1, "codex"],
            [0, "codex"],
            [5, "codex"],
            [10, "codex"],
            [11, "codex"],
            [None, "codex"],
            [5, "claude-code"],
            [None, "missing-agent"],
        ],
    )
    chart = result.chart(
        kind="histogram",
        x="minutes",
        color="agent",
        bins=[0, 5, 10],
        overflow=True,
        normalize="within_color",
    )
    spec = chart.to_dict()
    rows = spec["data"]["values"]
    codex = [row for row in rows if row["__mash_group"] == "codex"]
    claude = [row for row in rows if row["__mash_group"] == "claude-code"]
    assert [row["__mash_bin"] for row in codex] == ["< 0", "[0, 5)", "[5, 10]", "> 10"]
    assert [row["__mash_count"] for row in codex] == [1, 1, 2, 1]
    assert [row["__mash_count"] for row in claude] == [0, 0, 1, 0]
    assert [row["__mash_share"] for row in codex] == [0.2, 0.2, 0.4, 0.2]
    assert all(row["__mash_total"] == 5 and row["__mash_missing"] == 1 for row in codex)
    assert sum(row["__mash_share"] for row in claude) == 1
    assert sum(row["__mash_count"] for row in rows) == 6
    assert spec["encoding"]["y"]["scale"]["domain"] == [0, 1]
    assert spec["encoding"]["y"]["axis"]["format"] == ".0%"
    assert spec["usermeta"]["mash.insights"] == result.provenance.model_dump(
        mode="json"
    )
    assert result.rows[0] == [-1, "codex"]
    assert "<svg" in chart.to_svg()


def test_histogram_constant_data_and_close_edges(result_fixture):
    result = observations(result_fixture, [[1.0000001, "codex"], [1.0000001, "codex"]])
    chart = result.chart(
        kind="histogram", x="minutes", bins=[1.0000000, 1.0000001, 1.0000002]
    )
    rows = chart.to_dict()["data"]["values"]
    assert [row["__mash_count"] for row in rows] == [0, 2]
    assert rows[0]["__mash_bin"] != rows[1]["__mash_bin"]
    assert chart.to_dict()["encoding"]["y"]["field"] == "__mash_count"


@pytest.mark.parametrize("values", [[], [[None, "codex"]]])
def test_histogram_empty_or_only_missing_fails_explicitly(result_fixture, values):
    with pytest.raises(AnalyticsError, match="at least one finite"):
        observations(result_fixture, values).chart(
            kind="histogram", x="minutes", bins=[0, 5]
        )


@pytest.mark.parametrize("value", [-1, 6, math.inf, math.nan, True])
def test_histogram_never_silently_drops_invalid_or_outside_values(
    result_fixture, value
):
    with pytest.raises(AnalyticsError) as error:
        observations(result_fixture, [[value, "codex"]]).chart(
            kind="histogram", x="minutes", bins=[0, 5]
        )
    assert error.value.code == "invalid_chart"


@pytest.mark.parametrize(
    "options",
    [
        {},
        {"bins": [5, 0]},
        {"bins": [0, 0]},
        {"bins": [0, 5], "y": "minutes"},
        {"bins": [0, 5], "tooltip": ["agent"]},
        {"bins": [0, 5], "orientation": "horizontal"},
    ],
)
def test_histogram_invalid_options(result_fixture, options):
    with pytest.raises(AnalyticsError):
        observations(result_fixture, [[1, "codex"]]).chart(
            kind="histogram", x="minutes", **options
        )


def test_histogram_protocol_bins_are_bounded_and_finite():
    for edges in ([0], [0, math.nan], [0, math.inf], list(range(202))):
        with pytest.raises(ValidationError):
            ChartSpec(
                type="histogram", x="duration", bins=[float(edge) for edge in edges]
            )


@pytest.mark.parametrize("kind", ["pie", "donut"])
def test_pie_weights_shares_tooltips_and_exports(result_fixture, kind, tmp_path):
    result = observations(
        result_fixture, [[3, "codex"], [1, "claude-code"], [0, "cursor"]]
    )
    chart = result.chart(kind=kind, x="agent", y="minutes", title="Prompting by agent")
    spec = chart.to_dict()
    assert spec["mark"]["type"] == "arc"
    assert spec["mark"]["innerRadius"] == (85 if kind == "donut" else 0)
    assert [row["__mash_share"] for row in spec["data"]["values"]] == [0.75, 0.25, 0]
    assert spec["encoding"]["theta"]["field"] == "minutes"
    assert spec["encoding"]["tooltip"][-1]["format"] == ".1%"
    assert "<svg" in chart.to_svg()
    assert chart.to_png().startswith(b"\x89PNG")
    chart.save(tmp_path / "pie.html")
    html = (tmp_path / "pie.html").read_text()
    assert "ResizeObserver" in html and "fit-x" in html
    assert "<script src=" not in html


@pytest.mark.parametrize(
    "rows",
    [
        [],
        [[None, "codex"]],
        [[-1, "codex"]],
        [[0, "codex"]],
        [[math.inf, "codex"]],
        [[1, "codex"], [2, "codex"]],
        [[1e308, "codex"], [1e308, "claude-code"]],
    ],
)
def test_pie_rejects_misleading_weights_or_categories(result_fixture, rows):
    with pytest.raises(AnalyticsError):
        observations(result_fixture, rows).chart(kind="pie", x="agent", y="minutes")


def test_horizontal_bar_preserves_rank_and_uses_y_offsets(result_fixture):
    result = observations(
        result_fixture, [[8, "Claude Code × MacBook"], [2, "Codex × Xenia"]]
    )
    chart = result.chart(
        kind="bar",
        x="minutes",
        y="agent",
        orientation="horizontal",
        x_title="Prompt count",
        y_title="Agent and machine",
        tooltip=["agent", "minutes"],
    )
    spec = chart.to_dict()
    assert spec["mark"]["orient"] == "horizontal"
    assert spec["encoding"]["x"]["type"] == "quantitative"
    assert spec["encoding"]["y"]["sort"] is None
    assert spec["encoding"]["x"]["title"] == "Prompt count"
    assert spec["height"] == {"step": 26}
    assert len(spec["encoding"]["tooltip"]) == 2
    assert "Claude Code × MacBook" in chart.to_svg()
    result.columns.append(Column(name="machine", type="VARCHAR"))
    result.rows = [[8, "codex", "Xenia"], [2, "codex", "MacBook"]]
    grouped = result.chart(
        kind="bar", x="minutes", y="agent", color="machine", orientation="horizontal"
    ).to_dict()
    assert grouped["encoding"]["yOffset"] == {"field": "machine"}
    assert "xOffset" not in grouped["encoding"]


def test_temporal_heatmap_has_distinct_bands_on_both_axes(result_fixture):
    result = result_fixture(
        [("day", "DATE"), ("cohort", "DATE"), ("n", "BIGINT")],
        [
            [f"2026-11-{day + 1:02}", f"2026-10-{cohort + 1:02}", day + cohort]
            for day in range(3)
            for cohort in range(2)
        ],
    )
    chart = result.chart(kind="heatmap", x="day", y="cohort", color="n")
    spec = chart.to_dict()
    compiled = vl_convert.vegalite_to_vega(spec)
    for axis in ("x", "y"):
        assert spec["encoding"][axis]["type"] == "ordinal"
        assert (
            next(scale for scale in compiled["scales"] if scale["name"] == axis)["type"]
            == "band"
        )
    root = ElementTree.fromstring(chart.to_svg())
    cells = [
        node
        for node in root.iter()
        if node.attrib.get("role") == "graphics-symbol"
        and "day:" in node.attrib.get("aria-label", "")
    ]
    assert len(cells) == 6
    assert len({node.attrib.get("d") for node in cells}) == 6


def test_truncated_distribution_discloses_partial_denominator(result_fixture):
    result = observations(result_fixture, [[1, "codex"]])
    result.truncated = True
    spec = result.chart(kind="histogram", x="minutes", bins=[0, 5]).to_dict()
    assert spec["usermeta"]["mash.chart"]["truncated"] is True
    assert "truncated" in spec["title"]["subtitle"]


def test_histogram_process_contract_publishes_counts_and_definition(result_fixture):
    result = result_fixture([("minutes", "BIGINT")], [[index] for index in range(4)])
    request = REQUEST.validate_python(
        {
            "operation": "chart",
            "result": result.model_dump(),
            "chart": {"type": "histogram", "x": "minutes", "bins": [0, 2, 4]},
        }
    )
    response = execute(request)
    assert response["ok"]
    result = response["result"]
    assert result["visualization"]["y"] is None
    assert result["visualization"]["bins"] == [0, 2, 4]
    assert [row["__mash_count"] for row in result["vega_lite"]["data"]["values"]] == [
        2,
        2,
    ]


def test_distribution_group_counts_are_bounded(result_fixture):
    result = observations(result_fixture, [[1, str(index)] for index in range(101)])
    with pytest.raises(AnalyticsError, match="100 color groups"):
        result.chart(kind="histogram", x="minutes", color="agent", bins=[0, 5])
    with pytest.raises(AnalyticsError, match="100 categories"):
        result.chart(kind="pie", x="agent", y="minutes")

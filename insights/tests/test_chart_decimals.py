"""PostgreSQL exact NUMERIC results render through the ordinary chart entry point."""

import pytest

from mash.insights import AnalyticsError
from mash.insights.models import ChartSpec


@pytest.mark.parametrize("column_type", ["NUMERIC", "DECIMAL(30, 20)"])
def test_decimal_average_renders_without_changing_exact_result(
    result_fixture, column_type
):
    exact = "821.1442786069651741"
    result = result_fixture(
        [("agent", "VARCHAR"), ("mean_characters", column_type)],
        [["codex", exact], ["claude-code", None]],
    )
    original_csv = result.to_csv()
    chart = result.chart(kind="bar", x="agent", y="mean_characters")
    assert chart.result is result
    rows = chart.to_dict()["data"]["values"]
    assert rows[0]["mean_characters"] == float(exact)
    assert rows[1]["mean_characters"] is None
    assert "<svg" in chart.to_svg()
    result.visualization = ChartSpec(type="bar", x="agent", y="mean_characters")
    result.attach_chart()
    assert result.vega_lite["data"]["values"] == rows
    assert result.rows == [["codex", exact], ["claude-code", None]]
    assert result.to_csv() == original_csv


@pytest.mark.parametrize("kind", ["pie", "donut", "wordcloud"])
def test_decimal_weights_render_in_derived_charts(result_fixture, kind):
    result = result_fixture(
        [("term", "VARCHAR"), ("weight", "NUMERIC")],
        [["search", "2.5"], ["memory", "7.5"]],
    )
    chart = result.chart(kind=kind, x="term", y="weight")
    assert "<svg" in chart.to_svg()
    assert result.rows == [["search", "2.5"], ["memory", "7.5"]]


def test_decimal_histogram_binning_preserves_null_coverage(result_fixture):
    result = result_fixture([("minutes", "NUMERIC")], [["0"], ["2.5"], ["10"], [None]])
    chart = result.chart(kind="histogram", x="minutes", bins=[0, 5, 10])
    rows = chart.to_dict()["data"]["values"]
    assert [row["__mash_count"] for row in rows] == [2, 1]
    assert all(row["__mash_missing"] == 1 for row in rows)


@pytest.mark.parametrize("layout", [None, "regions"])
def test_decimal_scatter_coordinates_render(result_fixture, layout):
    result = result_fixture(
        [("x", "NUMERIC"), ("y", "NUMERIC"), ("group", "VARCHAR")],
        [["1.25", "-2.5", "search"], ["1.5", "-2.25", "search"]],
    )
    chart = result.chart(kind="scatter", x="x", y="y", color="group", layout=layout)
    assert "<svg" in chart.to_svg()
    assert result.rows[0] == ["1.25", "-2.5", "search"]


@pytest.mark.parametrize(
    "value", ["oops", "", "NaN", "sNaN", "Infinity", "1e400", "1e-400"]
)
def test_invalid_or_unrepresentable_decimals_fail_explicitly(result_fixture, value):
    result = result_fixture(
        [("agent", "VARCHAR"), ("average", "NUMERIC")], [["codex", value]]
    )
    with pytest.raises(AnalyticsError, match="Decimal chart values") as error:
        result.chart(kind="bar", x="agent", y="average")
    assert error.value.code == "invalid_chart"


def test_decimal_conversion_is_limited_to_used_numeric_columns(result_fixture):
    result = result_fixture(
        [("agent", "VARCHAR"), ("count", "BIGINT"), ("unused", "NUMERIC")],
        [["1.23", 4, "1e400"]],
    )
    chart = result.chart(kind="bar", x="agent", y="count")
    assert chart.to_dict()["data"]["values"][0]["agent"] == "1.23"
    with pytest.raises(AnalyticsError, match="numeric range"):
        result.chart(kind="bar", x="agent", y="count", tooltip=["unused"])


def test_non_decimal_numeric_string_is_still_invalid(result_fixture):
    result = result_fixture(
        [("agent", "VARCHAR"), ("average", "DOUBLE")], [["codex", "2.5"]]
    )
    with pytest.raises(AnalyticsError, match="finite numbers"):
        result.chart(kind="bar", x="agent", y="average")

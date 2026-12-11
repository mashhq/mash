"""A chart hint names result columns any renderer can draw; Mash draws nothing."""

import math

import pytest
from pydantic import ValidationError

from mash.insights import AnalyticsError
from mash.insights.__main__ import REQUEST, execute
from mash.insights.chart_validation import validate_hint
from mash.insights.models import ChartSpec


def check(result, **hint):
    validate_hint(result, ChartSpec.model_validate(hint))


def observations(result_fixture, values):
    result = result_fixture(
        [("minutes", "DOUBLE"), ("agent", "VARCHAR")], [[1.0, "codex"]]
    )
    return result.model_copy(update={"rows": values})


def test_results_carry_rows_and_the_hint_without_grammar(result_fixture, tmp_path):
    result = result_fixture(
        [("agent", "VARCHAR"), ("n", "BIGINT")], [["codex", 1], ["claude-code", 1]]
    )
    hint = ChartSpec(type="bar", x="agent", y="n", title="Agent activity")
    response = execute(
        REQUEST.validate_python(
            {
                "operation": "chart",
                "result": result.model_dump(mode="json"),
                "chart": hint.model_dump(mode="json"),
            }
        )
    )
    assert response["result"]["visualization"] == hint.model_dump(mode="json")
    assert response["result"]["rows"] == result.rows
    assert not {"vega", "vega_lite"} & response["result"].keys()
    result.save_csv(tmp_path / "data.csv")
    assert "agent,n" in (tmp_path / "data.csv").read_text()
    assert len(result.to_pandas()) == 2


def test_chart_request_refuses_a_hint_naming_missing_columns(result_fixture):
    result = result_fixture([("agent", "VARCHAR"), ("n", "BIGINT")], [["codex", 1]])
    with pytest.raises(AnalyticsError, match="columns"):
        execute(
            REQUEST.validate_python(
                {
                    "operation": "chart",
                    "result": result.model_dump(mode="json"),
                    "chart": {"type": "bar", "x": "missing", "y": "n"},
                }
            )
        )


def test_hint_rejects_bad_columns(result_fixture):
    result = result_fixture(
        [("agent", "VARCHAR"), ("n", "BIGINT")], [["codex", 1], ["claude-code", 1]]
    )
    with pytest.raises(AnalyticsError):
        check(result, type="bar", x="missing", y="n")
    with pytest.raises(AnalyticsError):
        check(result, type="line", x="n", y="agent")
    check(result, type="bar", x="agent", y="n")


def test_facet_column_and_panel_bounds(result_fixture):
    result = result_fixture(
        [("x", "BIGINT"), ("y", "BIGINT")], [[i, i] for i in range(52)]
    )
    with pytest.raises(AnalyticsError, match="51 panels"):
        check(result, type="scatter", x="x", y="y", facet="x")
    with pytest.raises(AnalyticsError, match="scatter"):
        check(result, type="bar", x="x", y="y", facet="x")
    with pytest.raises(AnalyticsError, match="columns"):
        check(result, type="scatter", x="x", y="y", facet="missing")


@pytest.mark.parametrize("column_type", ["NUMERIC", "DECIMAL(30, 20)"])
def test_exact_decimals_are_accepted_and_rows_keep_them(result_fixture, column_type):
    exact = "821.1442786069651741"
    result = result_fixture(
        [("agent", "VARCHAR"), ("mean_characters", column_type)],
        [["codex", exact], ["claude-code", None]],
    )
    check(result, type="bar", x="agent", y="mean_characters")
    assert result.rows == [["codex", exact], ["claude-code", None]]
    weights = result.model_copy(update={"rows": [["codex", exact], ["opencode", "2"]]})
    check(weights, type="pie", x="agent", y="mean_characters")
    check(weights, type="wordcloud", x="agent", y="mean_characters")


@pytest.mark.parametrize(
    "value", ["oops", "", "NaN", "sNaN", "Infinity", "1e400", "1e-400"]
)
def test_invalid_or_unrepresentable_decimals_fail_explicitly(result_fixture, value):
    result = result_fixture(
        [("agent", "VARCHAR"), ("average", "NUMERIC")], [["codex", value]]
    )
    with pytest.raises(AnalyticsError, match="Decimal chart values") as error:
        check(result, type="bar", x="agent", y="average")
    assert error.value.code == "invalid_chart"


def test_decimal_checks_are_limited_to_used_columns(result_fixture):
    result = result_fixture(
        [("agent", "VARCHAR"), ("count", "BIGINT"), ("unused", "NUMERIC")],
        [["1.23", 4, "1e400"]],
    )
    check(result, type="bar", x="agent", y="count")
    with pytest.raises(AnalyticsError, match="numeric range"):
        check(result, type="bar", x="agent", y="count", tooltip=["unused"])


def test_non_decimal_numeric_string_is_still_invalid(result_fixture):
    result = result_fixture(
        [("agent", "VARCHAR"), ("average", "DOUBLE")], [["codex", "2.5"]]
    )
    with pytest.raises(AnalyticsError, match="finite numbers"):
        check(result, type="bar", x="agent", y="average")


def test_histogram_accepts_overflow_and_missing_observations(result_fixture):
    result = observations(
        result_fixture, [[-1.0, "codex"], [None, "codex"], [9.0, "claude-code"]]
    )
    check(result, type="histogram", x="minutes", bins=[0, 5], overflow=True)
    check(result, type="histogram", x="minutes", color="agent", bins=[-1, 9])


@pytest.mark.parametrize("values", [[], [[None, "codex"]]])
def test_histogram_empty_or_only_missing_fails_explicitly(result_fixture, values):
    with pytest.raises(AnalyticsError, match="at least one finite"):
        check(
            observations(result_fixture, values),
            type="histogram",
            x="minutes",
            bins=[0, 5],
        )


@pytest.mark.parametrize("value", [-1, 6, math.inf, math.nan, True])
def test_histogram_never_silently_drops_invalid_or_outside_values(
    result_fixture, value
):
    with pytest.raises(AnalyticsError) as error:
        check(
            observations(result_fixture, [[value, "codex"]]),
            type="histogram",
            x="minutes",
            bins=[0, 5],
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
        check(
            observations(result_fixture, [[1, "codex"]]),
            type="histogram",
            x="minutes",
            **options,
        )


def test_histogram_protocol_bins_are_bounded_and_finite():
    for edges in ([0], [0, math.nan], [0, math.inf], list(range(202))):
        with pytest.raises(ValidationError):
            ChartSpec(
                type="histogram", x="duration", bins=[float(edge) for edge in edges]
            )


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
        check(observations(result_fixture, rows), type="pie", x="agent", y="minutes")


def test_distribution_group_counts_are_bounded(result_fixture):
    result = observations(result_fixture, [[1, str(index)] for index in range(101)])
    with pytest.raises(AnalyticsError, match="100 color groups"):
        check(result, type="histogram", x="minutes", color="agent", bins=[0, 5])
    with pytest.raises(AnalyticsError, match="100 categories"):
        check(result, type="pie", x="agent", y="minutes")


def region_table(result_fixture, count, groups):
    return result_fixture(
        [("horizontal", "DOUBLE"), ("vertical", "DOUBLE"), ("category", "VARCHAR")],
        [
            [float(index), math.sin(index), str(index % groups)]
            for index in range(count)
        ],
    )


REGIONS = {
    "type": "scatter",
    "x": "horizontal",
    "y": "vertical",
    "color": "category",
    "layout": "regions",
}


def test_region_limits_and_facet_compatibility(result_fixture):
    result = region_table(result_fixture, 52, 52)
    with pytest.raises(AnalyticsError, match="51 groups"):
        check(result, **REGIONS)
    result.rows = [[float(index), 0.0, index] for index in range(50)]
    result.rows.extend([[0.0, 0.0, True], [0.0, 0.0, 1.0]])
    with pytest.raises(AnalyticsError, match="51 groups"):
        check(result, **REGIONS)
    result = region_table(result_fixture, 2, 2)
    check(result, **REGIONS)
    with pytest.raises(AnalyticsError, match="no facet"):
        check(result, **REGIONS, facet="category")
    check(result, **{**REGIONS, "layout": None}, facet="category")
    result.rows[0][0] = None
    with pytest.raises(AnalyticsError, match="finite"):
        check(result, **REGIONS)


@pytest.mark.parametrize("weight", [0, -1, math.nan, math.inf, True, "large", None])
def test_word_cloud_rejects_invalid_weights(result_fixture, weight):
    result = result_fixture(
        [("term", "VARCHAR"), ("weight", "DOUBLE")], [["search", 1.0]]
    )
    result.rows[0][1] = weight
    with pytest.raises(AnalyticsError, match="positive finite"):
        check(result, type="wordcloud", x="term", y="weight")


def test_word_cloud_bounds_and_reserved_fields(result_fixture):
    rows = [[f"term {index}", 1.0] for index in range(26)]
    result = result_fixture([("term", "VARCHAR"), ("weight", "DOUBLE")], rows)
    with pytest.raises(AnalyticsError, match="at most 25"):
        check(result, type="wordcloud", x="term", y="weight")
    reserved = result_fixture(
        [("term", "VARCHAR"), ("weight", "DOUBLE"), ("__mash_color", "VARCHAR")],
        [["search", 1.0, "#ffffff"]],
    )
    with pytest.raises(AnalyticsError, match="presentation fields"):
        check(reserved, type="wordcloud", x="term", y="weight")

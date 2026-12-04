"""Altair owns the grammar while Mash owns data and rendering boundaries."""

import altair as alt
import pytest
from vl_convert import vl_convert

from mash.insights import Limits, connect


def test_typed_chart_is_valid_current_grammar_with_literal_fields(snapshot):
    with connect(snapshot=snapshot) as session:
        result = session.sql(
            "SELECT 'Codex' AS \"agent.name[0]\", 4 AS \"n:Q\", 'codex' AS series"
        )
    specification = result.chart(
        kind="bar", x="agent.name[0]", y="n:Q", color="series"
    ).to_dict()
    assert specification["$schema"] == alt.SCHEMA_URL
    assert "/vega-lite/v6." in specification["$schema"]
    alt.Chart.validate(specification)
    assert specification["encoding"]["x"]["field"] == r"agent\.name\[0\]"
    assert specification["encoding"]["y"]["field"] == "n:Q"
    assert specification["data"]["values"] == [
        {"agent.name[0]": "Codex", "n:Q": 4, "series": "codex", "__mash_row": 0}
    ]
    assert specification["usermeta"]["mash.insights"] == result.provenance.model_dump(
        mode="json"
    )
    compiled = vl_convert.vegalite_to_vega(specification)
    assert compiled["legends"][0]["encode"]["labels"]["update"]["text"][
        "signal"
    ].endswith("[datum.label] || datum.label")


@pytest.mark.parametrize("transformer", ["json", "csv", "vegafusion"])
def test_global_altair_plugins_cannot_replace_inline_data_or_theme(
    snapshot, transformer
):
    with connect(snapshot=snapshot) as session:
        result = session.sql(
            "SELECT range AS x, range + 1 AS y FROM range(6001)",
            limits=Limits(max_rows=6001),
        )
    chart = result.chart(kind="line", x="x", y="y")
    expected = chart.to_dict()
    # File-writing transformers and VegaFusion are deliberately never invoked.
    # Keep the caller's registry configuration active throughout construction.
    # Altair's context-manager __exit__ annotation is incompatible with ty.
    with alt.theme.enable("dark"), alt.data_transformers.enable(transformer):  # ty: ignore[invalid-context-manager]
        actual = chart.to_dict()
        assert alt.theme.active == "dark"
        assert alt.data_transformers.active == transformer
    assert actual == expected
    assert "datasets" not in actual
    assert "url" not in actual["data"]
    assert len(actual["data"]["values"]) == 6001
    assert actual["data"]["values"][-1]["__mash_row"] == 6000


def test_nominal_color_domain_remains_explicit(snapshot):
    with connect(snapshot=snapshot) as session:
        result = session.sql("SELECT 1 AS x, 2 AS y, 'Codex' AS agent")
    specification = result.chart(
        kind="scatter",
        x="x",
        y="y",
        color="agent",
        color_domain=["Claude Code", "Codex"],
    ).to_dict()
    assert specification["encoding"]["color"]["scale"] == {
        "domain": ["Claude Code", "Codex"]
    }

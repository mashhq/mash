"""Typed Vega-Lite construction for materialized analytical results."""

from __future__ import annotations

from collections import Counter
from typing import TYPE_CHECKING, Literal

import altair as alt
import orjson

from .analysis.models import AnalysisProvenance
from .chart_style import AGENT_LABEL_EXPRESSION, configuration

if TYPE_CHECKING:
    from .models import ChartSpec
    from .result import QueryResult

NUMERIC_TYPES = (
    "INT",
    "BIGINT",
    "SMALLINT",
    "TINYINT",
    "HUGEINT",
    "UBIGINT",
    "DECIMAL",
    "NUMERIC",
    "DOUBLE",
    "FLOAT",
    "REAL",
)
FieldType = Literal["nominal", "quantitative", "temporal", "ordinal"]
MARKS: dict[str, Literal["point", "rect", "bar", "area", "line"]] = {
    "scatter": "point",
    "heatmap": "rect",
    "bar": "bar",
    "stacked_bar": "bar",
    "stacked_area": "area",
    "line": "line",
    "range_bar": "bar",
}


def field_type(sql_type: str) -> FieldType:
    if sql_type.startswith(NUMERIC_TYPES):
        return "quantitative"
    if sql_type.startswith(("DATE", "TIMESTAMP")):
        return "temporal"
    return "nominal"


def literal_field(field: str) -> str:
    # Vega field access treats punctuation as paths unless escaped.
    return (
        field.replace("\\", "\\\\")
        .replace(".", "\\.")
        .replace("[", "\\[")
        .replace("]", "\\]")
    )


def axis(
    kind: FieldType, temporal_bars: bool, same_color: bool
) -> alt.Axis | alt.UndefinedType:
    if kind not in {"nominal", "ordinal"}:
        return alt.Undefined
    return alt.Axis(
        labelAngle=-35 if same_color else 0,
        labelOverlap="greedy",
        labelLimit=260 if temporal_bars else 160,
        labelLineHeight=16 if temporal_bars else alt.Undefined,
        labelExpr=(
            "datum.value === null ? 'Missing' : "
            r"test(/^\d{4}-\d{2}-\d{2}(?:T00:00:00(?:\.0+)?(?:Z|\+00:00)?)?$/, "
            "datum.label) ? [slice(datum.label, 5, 10), "
            "slice(datum.label, 0, 4)] : split(datum.label, 'T')"
        )
        if temporal_bars
        else alt.Undefined,
    )


def scale(kind: FieldType) -> alt.Scale | alt.UndefinedType:
    return alt.Scale(type="utc") if kind == "temporal" else alt.Undefined


def order(kind: FieldType) -> None | alt.UndefinedType:
    return None if kind in {"nominal", "ordinal"} else alt.Undefined


def singleton_points(
    rows: list[dict], spec: ChartSpec
) -> alt.OverlayMarkDef | alt.UndefinedType:
    if spec.type != "line":
        return alt.Undefined
    assert spec.y is not None
    valid_rows = [
        row for row in rows if row[spec.x] is not None and row[spec.y] is not None
    ]
    counts = Counter(row.get(spec.color) for row in valid_rows)
    singleton_ids = [
        row["__mash_row"] for row in valid_rows if counts[row.get(spec.color)] == 1
    ]
    if not singleton_ids:
        return alt.Undefined
    # A one-observation line has no segment to draw. Native point overlays keep
    # its color, tooltip and row identity while other series keep their lines.
    return alt.OverlayMarkDef(
        filled=True,
        size=alt.ExprRef(
            expr=f"indexof({orjson.dumps(singleton_ids).decode()}, "
            "datum.__mash_row) >= 0 ? 64 : 0"
        ),
    )


def chart_spec(result: QueryResult, spec: ChartSpec) -> dict:
    assert spec.y is not None
    columns = {column.name: column for column in result.columns}
    x_type, y_type = field_type(columns[spec.x].type), field_type(columns[spec.y].type)
    horizontal = spec.orientation == "horizontal"
    temporal_bars = (
        spec.type in {"bar", "stacked_bar", "heatmap"} and x_type == "temporal"
    )
    temporal_y = spec.type == "heatmap" or horizontal
    temporal_y = temporal_y and y_type == "temporal"
    # A heatmap's rows interleave both axes, so their order cannot order both:
    # numbers and dates become bands sorted ascending, while text keeps the
    # order the query gave it.
    ascending = (
        {axis for axis, kind in (("x", x_type), ("y", y_type)) if kind != "nominal"}
        if spec.type == "heatmap"
        else set()
    )
    if temporal_bars:
        # Keep SQL groups as full-width bands with their exact ISO keys, including
        # fractions finer than JavaScript dates retain.
        x_type = "ordinal"
    if temporal_y:
        y_type = "ordinal"
    if spec.type == "heatmap":
        # Every SQL row describes a cell. Continuous axes without x2/y2 make
        # rect marks cover the entire plot, concealing differences between bins.
        x_type = "ordinal" if x_type == "quantitative" else x_type
        y_type = "ordinal" if y_type == "quantitative" else y_type
    titles: dict[str, str | None] = {}
    cluster_map = False
    if isinstance(result.provenance, AnalysisProvenance):
        unit = "Chat" if result.provenance.request.unit == "chat" else "Turn"
        titles = {
            "weighted_units": f"{unit} contribution",
            "unit_count": f"{unit}s",
            "matched_units": f"{unit}s",
            "label": None,
            "period": None,
        }
        cluster_map = (
            spec.type == "scatter" and result.provenance.operation == "clusters"
        )
    category = spec.y if horizontal else spec.x
    same_color = spec.type == "bar" and spec.color == category
    x = alt.X(
        field=literal_field(spec.x),
        type=x_type,
        title=None
        if cluster_map
        else spec.x_title or titles.get(spec.x, spec.x.replace("_", " ")),
        scale=alt.Scale(zero=False) if cluster_map else scale(x_type),
        sort="ascending" if "x" in ascending else order(x_type),
        axis=None if cluster_map else axis(x_type, temporal_bars, same_color),
        stack=None if horizontal and spec.type == "bar" else alt.Undefined,
    )
    y = alt.Y(
        field=literal_field(spec.y),
        type=y_type,
        title=None
        if cluster_map
        else spec.y_title or titles.get(spec.y, spec.y.replace("_", " ")),
        scale=alt.Scale(zero=False) if cluster_map else scale(y_type),
        sort="ascending" if "y" in ascending else order(y_type),
        axis=None if cluster_map else axis(y_type, temporal_y, False),
        stack=None if spec.type in {"bar", "range_bar"} else alt.Undefined,
    )
    color = alt.Undefined
    if spec.color is not None:
        color_type = field_type(columns[spec.color].type)
        color_scale = scale(color_type)
        if color_type == "nominal" and spec.color_domain is not None:
            color_scale = alt.Scale(domain=spec.color_domain)
        if temporal_bars and spec.color == spec.x:
            color_type, color_scale = "nominal", alt.Undefined
        color = alt.Color(
            field=literal_field(spec.color),
            type=color_type,
            title=titles.get(spec.color, spec.color),
            sort=order(color_type),
            scale=color_scale,
            legend=None if same_color else alt.Legend(labelExpr=AGENT_LABEL_EXPRESSION),
        )
    offset = alt.Undefined
    y_offset = alt.Undefined
    if spec.type == "bar" and spec.color is not None and spec.color != category:
        offset = alt.XOffset(
            field=literal_field(spec.color),
            title=titles.get(spec.color, alt.Undefined),
        )
        if horizontal:
            y_offset = alt.YOffset(field=literal_field(spec.color))
            offset = alt.Undefined
    rows = [
        {**dict(zip(columns, row, strict=True)), "__mash_row": index}
        for index, row in enumerate(result.rows)
    ]
    mark = alt.MarkDef(
        type=MARKS[spec.type],
        tooltip=True,
        point=singleton_points(rows, spec),
        filled=True if cluster_map else alt.Undefined,
        size=90 if cluster_map else alt.Undefined,
        opacity=0.8 if cluster_map else alt.Undefined,
        orient="horizontal" if horizontal else alt.Undefined,
    )
    if spec.type == "range_bar":
        x = x.title(None)
        y = y.title(None)
        if spec.y == "topic_id" and "topic_label" in columns:
            phase_labels = {str(row["topic_id"]): row["topic_label"] for row in rows}
            y = y.axis(
                alt.Axis(
                    labelExpr=f"({orjson.dumps(phase_labels).decode()})[datum.value]",
                    labelLimit=260,
                )
            )
        if isinstance(color, alt.Color):
            color = color.legend(None)
    labels = {
        str(row.get("cluster_id")): str(row.get("label"))
        for row in rows
        if cluster_map and row.get("cluster_id") is not None
    }
    label_expression = (
        "datum.value == null ? 'Ungrouped' : "
        f"(({orjson.dumps(labels).decode()})[datum.value] || (datum.value))"
    )
    if cluster_map and spec.color in {"cluster_id", "label"}:
        domain = spec.color_domain or (
            list(labels) if spec.color == "cluster_id" else list(labels.values())
        )
        color = alt.Color(
            field=spec.color,
            type="nominal",
            title=None,
            scale=alt.Scale(domain=domain),
            legend=None
            if spec.facet
            else alt.Legend(
                values=list(labels)
                if spec.color == "cluster_id"
                else list(dict.fromkeys(labels.values())),
                labelExpr=label_expression
                if spec.color == "cluster_id"
                else alt.Undefined,
            ),
        )
    opacity = alt.Undefined
    if cluster_map and isinstance(color, alt.Color):
        color = alt.condition("datum.cluster_id === null", alt.value("#79766f"), color)
        opacity = alt.condition(
            "datum.cluster_id === null", alt.value(0.45), alt.value(0.9)
        )
    # Named InlineData bypasses caller-installed dataframe transformers and
    # dataset consolidation, preserving local data and exact row identities.
    chart: alt.Chart | alt.FacetChart = alt.Chart(
        data=alt.InlineData(name="mash", values=rows),
        mark=mark,
        width=640,
        height=alt.Step(26) if spec.type == "range_bar" or horizontal else 360,
    ).encode(x=x, y=y, color=color, xOffset=offset, yOffset=y_offset, opacity=opacity)
    if spec.x_end is not None:
        chart = chart.encode(x2=alt.X2(field=literal_field(spec.x_end)))
    if spec.type == "range_bar" or spec.tooltip is not None:
        chart = chart.encode(
            tooltip=[
                alt.Tooltip(
                    field=literal_field(name),
                    type=field_type(columns[name].type),
                    title=name.replace("_", " "),
                )
                for name in (spec.tooltip if spec.tooltip is not None else columns)
            ]
        )
    if spec.facet is not None:
        chart = alt.FacetChart(
            data=chart.data,
            spec=chart.properties(data=alt.Undefined, width=280, height=140),
            facet=alt.Facet(
                field=literal_field(spec.facet),
                type="nominal",
                sort=spec.color_domain if spec.facet == spec.color else None,
                title=None,
                header=alt.Header(
                    labelExpr=label_expression if cluster_map else alt.Undefined,
                    labelColor="#f3efe6",
                    labelFontSize=13,
                    labelLimit=280,
                    labelOrient="top",
                    labelPadding=14,
                ),
            ),
            columns=2,
            spacing=24,
            resolve=alt.Resolve(
                scale=alt.ScaleResolveMap(x="independent", y="independent")
            ),
        )
    config = configuration()
    if cluster_map and spec.facet is not None:
        config.view = alt.ViewConfig(stroke="#38352e", cornerRadius=6)
    if spec.type == "heatmap":
        # A combination with no row draws no cell. The grid's own colour shows
        # it as empty, where the dark background would read as a black value.
        config.view = alt.ViewConfig(stroke=None, fill="#38352e")
    chart = chart.properties(
        config=config,
        usermeta={"mash.insights": result.provenance.model_dump(mode="json")},
    )
    if spec.title is not None:
        chart = chart.properties(title=spec.title)
    # Skip global themes and pre-transform plugins without mutating their
    # registries. Altair still validates every typed chart against its schema.
    output = chart.to_dict(context={"top_level": False, "pre_transform": False})
    return {"$schema": alt.SCHEMA_URL, **output}

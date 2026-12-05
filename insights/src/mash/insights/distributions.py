"""Deterministic histogram bins and weighted pie charts through Vega-Lite."""

from __future__ import annotations

import math
from bisect import bisect_right
from dataclasses import dataclass
from typing import TYPE_CHECKING

import altair as alt
import orjson

from .chart_style import AGENT_LABEL_EXPRESSION, configuration
from .errors import AnalyticsError
from .models import Scalar
from .vegalite import field_type, literal_field

if TYPE_CHECKING:
    from .models import ChartSpec
    from .result import QueryResult


@dataclass
class BinGroup:
    value: Scalar
    counts: list[int]
    missing: int = 0


def boundary_label(value: float) -> str:
    # Shortest round-trip representation prevents close edges sharing a label.
    return str(int(value)) if value.is_integer() else repr(value)


def histogram_rows(result: QueryResult, spec: ChartSpec) -> list[dict]:
    assert spec.bins is not None
    edges = spec.bins
    labels = [
        f"[{boundary_label(left)}, {boundary_label(right)}"
        f"{']' if index == len(edges) - 2 else ')'}"
        for index, (left, right) in enumerate(zip(edges, edges[1:], strict=False))
    ]
    if spec.overflow:
        labels = [
            f"< {boundary_label(edges[0])}",
            *labels,
            f"> {boundary_label(edges[-1])}",
        ]
    names = [column.name for column in result.columns]
    x_index = names.index(spec.x)
    color_index = names.index(spec.color) if spec.color is not None else None
    groups: dict[bytes, BinGroup] = {}
    for row in result.rows:
        group_value = row[color_index] if color_index is not None else None
        key = orjson.dumps(group_value)
        group = groups.setdefault(key, BinGroup(group_value, [0] * len(labels)))
        if len(groups) > 100:
            raise AnalyticsError(
                "invalid_chart", "Histograms support at most 100 color groups."
            )
        value = row[x_index]
        if value is None:
            group.missing += 1
            continue
        if (
            isinstance(value, bool)
            or not isinstance(value, (int, float))
            or not math.isfinite(value)
        ):
            raise AnalyticsError(
                "invalid_chart",
                "Histogram observations must be finite numbers or null.",
            )
        if value < edges[0]:
            index = 0
        elif value > edges[-1]:
            index = len(labels) - 1
        else:
            index = min(bisect_right(edges, value) - 1, len(edges) - 2) + int(
                spec.overflow
            )
        if not spec.overflow and not edges[0] <= value <= edges[-1]:
            raise AnalyticsError(
                "invalid_chart",
                "Histogram values exceed the bin edges. Enable overflow or widen bins.",
            )
        group.counts[index] += 1
    if not any(sum(group.counts) for group in groups.values()):
        raise AnalyticsError(
            "invalid_chart", "A histogram needs at least one finite observation."
        )
    rows = []
    for group in groups.values():
        total = sum(group.counts)
        for index, (label, count) in enumerate(zip(labels, group.counts, strict=True)):
            rows.append(
                {
                    "__mash_bin": label,
                    "__mash_bin_order": index,
                    "__mash_count": count,
                    "__mash_total": total,
                    "__mash_missing": group.missing,
                    "__mash_share": count / total if total else 0,
                    "__mash_group": group.value,
                    "__mash_row": len(rows),
                }
            )
    return rows


def pie_rows(result: QueryResult, spec: ChartSpec) -> list[dict]:
    assert spec.y is not None
    if spec.color is not None and spec.color != spec.x:
        raise AnalyticsError(
            "invalid_chart", "Pie color must use the category x column."
        )
    if len(result.rows) > 100:
        raise AnalyticsError(
            "invalid_chart", "Pie charts support at most 100 categories."
        )
    names = [column.name for column in result.columns]
    x_index, y_index = names.index(spec.x), names.index(spec.y)
    weights = []
    categories = set()
    for row in result.rows:
        weight = row[y_index]
        if (
            isinstance(weight, bool)
            or not isinstance(weight, (int, float))
            or not math.isfinite(weight)
            or weight < 0
        ):
            raise AnalyticsError(
                "invalid_chart", "Pie weights must be nonnegative finite numbers."
            )
        category = orjson.dumps(row[x_index])
        if category in categories:
            raise AnalyticsError(
                "invalid_chart",
                "Pie charts require one row per category. "
                "Aggregate duplicate categories in SQL.",
            )
        categories.add(category)
        weights.append(weight)
    try:
        total = math.fsum(weights)
    except OverflowError:
        raise AnalyticsError(
            "invalid_chart", "The total pie weight must be finite."
        ) from None
    if not total > 0:
        raise AnalyticsError(
            "invalid_chart", "A pie chart needs a positive total weight."
        )
    return [
        {
            **dict(zip(names, row, strict=True)),
            "__mash_share": weight / total,
            "__mash_row": index,
        }
        for index, (row, weight) in enumerate(zip(result.rows, weights, strict=True))
    ]


def distribution_spec(result: QueryResult, spec: ChartSpec) -> dict:
    chart = (
        histogram_chart(result, spec)
        if spec.type == "histogram"
        else pie_chart(result, spec)
    )
    chart = chart.properties(
        width=640,
        height=360,
        config=configuration(),
        usermeta={
            "mash.insights": result.provenance.model_dump(mode="json"),
            "mash.chart": {
                "definition": spec.model_dump(mode="json"),
                "truncated": result.truncated,
            },
        },
    )
    if spec.title is not None:
        chart = chart.properties(title=spec.title)
    if result.truncated:
        chart = chart.properties(
            title=alt.Title(
                text=spec.title or "Query result distribution",
                subtitle="Based on truncated query rows",
            )
        )
    output = chart.to_dict(context={"top_level": False, "pre_transform": False})
    return {"$schema": alt.SCHEMA_URL, **output}


def histogram_chart(result: QueryResult, spec: ChartSpec) -> alt.Chart:
    normalized = spec.normalize == "within_color"
    rows = histogram_rows(result, spec)
    tooltip = [
        alt.Tooltip("__mash_bin:N", title=spec.x_title or spec.x.replace("_", " ")),
        alt.Tooltip("__mash_count:Q", title="Count", format=","),
        alt.Tooltip("__mash_total:Q", title="Group observations", format=","),
        alt.Tooltip("__mash_share:Q", title="Share within group", format=".1%"),
        alt.Tooltip("__mash_missing:Q", title="Missing observations", format=","),
    ]
    color = alt.Undefined
    offset = alt.Undefined
    if spec.color is not None:
        tooltip.insert(
            0, alt.Tooltip("__mash_group:N", title=spec.color.replace("_", " "))
        )
        color = alt.Color(
            "__mash_group:N",
            title=spec.color.replace("_", " "),
            scale=alt.Scale(domain=spec.color_domain)
            if spec.color_domain is not None
            else alt.Undefined,
            legend=alt.Legend(labelExpr=AGENT_LABEL_EXPRESSION),
        )
        offset = alt.XOffset("__mash_group:N", sort=None)
    return alt.Chart(
        data=alt.InlineData(name="mash", values=rows), mark=alt.MarkDef(type="bar")
    ).encode(
        x=alt.X(
            "__mash_bin:O",
            sort=None,
            title=spec.x_title or spec.x.replace("_", " "),
            axis=alt.Axis(labelAngle=-35, labelOverlap="greedy"),
        ),
        y=alt.Y(
            "__mash_share:Q" if normalized else "__mash_count:Q",
            title=spec.y_title or ("Share within group" if normalized else "Count"),
            axis=alt.Axis(format=".0%" if normalized else ",d"),
            scale=alt.Scale(domain=[0, 1]) if normalized else alt.Undefined,
            stack=None,
        ),
        color=color,
        xOffset=offset,
        tooltip=tooltip,
    )


def pie_chart(result: QueryResult, spec: ChartSpec) -> alt.Chart:
    assert spec.y is not None
    columns = {column.name: column for column in result.columns}
    fields = list(dict.fromkeys([spec.x, spec.y, *(spec.tooltip or [])]))
    tooltip = [
        alt.Tooltip(
            field=literal_field(name),
            type=field_type(columns[name].type),
            title=name.replace("_", " "),
        )
        for name in fields
    ]
    tooltip.append(alt.Tooltip("__mash_share:Q", title="Share", format=".1%"))
    return alt.Chart(
        data=alt.InlineData(name="mash", values=pie_rows(result, spec)),
        mark=alt.MarkDef(
            type="arc",
            innerRadius=85 if spec.type == "donut" else 0,
            stroke="#141311",
            strokeWidth=2,
        ),
    ).encode(
        theta=alt.Theta(field=literal_field(spec.y), type="quantitative", stack=True),
        color=alt.Color(
            field=literal_field(spec.x),
            type="nominal",
            title=spec.x_title or spec.x.replace("_", " "),
            sort=None,
            scale=alt.Scale(domain=spec.color_domain)
            if spec.color_domain is not None
            else alt.Undefined,
            legend=alt.Legend(labelExpr=AGENT_LABEL_EXPRESSION),
        ),
        order=alt.Order("__mash_row:Q"),
        tooltip=tooltip,
    )

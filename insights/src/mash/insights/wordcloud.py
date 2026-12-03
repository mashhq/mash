"""Bounded native Vega word-cloud specifications with measured input weights."""

from __future__ import annotations

import math
from typing import TYPE_CHECKING

import orjson

from .analysis.models import AnalysisProvenance
from .errors import AnalyticsError
from .models import ChartSpec

if TYPE_CHECKING:
    from .result import QueryResult

LAYOUT_FIELDS = [
    "__mash_x",
    "__mash_y",
    "__mash_font",
    "__mash_size",
    "__mash_style",
    "__mash_weight",
    "__mash_angle",
]
COLORS = [
    "#f0be3c",
    "#85b8cc",
    "#bb9ad7",
    "#83b398",
    "#df9b7c",
    "#cf9ab6",
    "#c4c0af",
    "#629da3",
]


def validate_wordcloud(result: QueryResult, specification: ChartSpec) -> None:
    names = [column.name for column in result.columns]
    if len(result.rows) > 25 or any(
        name in [*LAYOUT_FIELDS, "__mash_color"] for name in names
    ):
        raise AnalyticsError(
            "invalid_chart",
            "Word clouds accept at most 25 rows "
            "and reserve __mash_ presentation fields.",
        )
    text_index, weight_index = (
        names.index(specification.x),
        names.index(specification.y),
    )
    for row in result.rows:
        text, weight = row[text_index], row[weight_index]
        if (
            not isinstance(text, str)
            or not text.strip()
            or isinstance(weight, bool)
            or not isinstance(weight, (int, float))
            or not math.isfinite(weight)
            or weight <= 0
        ):
            raise AnalyticsError(
                "invalid_chart",
                "Word clouds require text and positive finite numeric weights.",
            )


def wordcloud_spec(result: QueryResult, specification: ChartSpec) -> dict:
    names = [column.name for column in result.columns]
    values = [
        {**dict(zip(names, row, strict=True)), "__mash_row": index}
        for index, row in enumerate(result.rows)
    ]
    if isinstance(result.provenance, AnalysisProvenance):
        presentation = result.provenance.presentation
        overrides = {entry.term: entry.color for entry in presentation.word_colors}
        for index, value in enumerate(values):
            color = overrides.get(str(value[specification.x]))
            if color is None and presentation.wordcloud_color_mode == "multicolor":
                color = COLORS[index % len(COLORS)]
            if color is not None:
                value["__mash_color"] = color
    # Vega field references interpret punctuation as paths unless escaped.
    fields = {
        name: name.replace("\\", "\\\\")
        .replace(".", "\\.")
        .replace("[", "\\[")
        .replace("]", "\\]")
        for name in names
    }
    text_field, weight_field = fields[specification.x], fields[specification.y]
    color_expression = orjson.dumps(COLORS[0]).decode()
    scales = []
    if specification.color is not None:
        scales.append(
            {
                "name": "theme",
                "type": "ordinal",
                "domain": specification.color_domain
                or {"data": "words", "field": fields[specification.color]},
                "range": "category",
            }
        )
        color_expression = (
            "scale('theme', datum[" + orjson.dumps(specification.color).decode() + "])"
        )
    output = {
        "$schema": "https://vega.github.io/schema/vega/v5.json",
        "width": 640,
        "height": 360,
        "padding": 20,
        "background": "#141311",
        "description": "Words sized by their measured association within this theme.",
        "signals": [
            {"name": "cloudFont", "value": "sans-serif"},
            {"name": "cloudColor", "value": None},
        ],
        "data": [
            {
                "name": "words",
                "values": values,
                "transform": [
                    {
                        "type": "wordcloud",
                        "size": [{"signal": "width"}, {"signal": "height"}],
                        "text": {"field": text_field},
                        "font": {"signal": "cloudFont"},
                        "fontWeight": 500,
                        "fontSize": {"field": weight_field},
                        "fontSizeRange": [
                            12,
                            {"signal": "min(64, max(20, min(width / 9, height / 5)))"},
                        ],
                        "rotate": 0,
                        "padding": 3,
                        "as": LAYOUT_FIELDS,
                    }
                ],
            }
        ],
        "scales": scales,
        "marks": [
            {
                "type": "text",
                "from": {"data": "words"},
                "encode": {
                    "update": {
                        "x": {"field": "__mash_x"},
                        "y": {"field": "__mash_y"},
                        "text": {"field": text_field},
                        "font": {"field": "__mash_font"},
                        "fontSize": {"field": "__mash_size"},
                        "fontWeight": {"field": "__mash_weight"},
                        "angle": {"field": "__mash_angle"},
                        "align": {"value": "center"},
                        "baseline": {"value": "alphabetic"},
                        "fill": {
                            "signal": "datum.__mash_color || cloudColor || "
                            + color_expression
                        },
                        "opacity": {
                            "signal": "datum.__mash_row < 3 ? 1 : "
                            "datum.__mash_row < 10 ? 0.8 : 0.6"
                        },
                        "tooltip": {
                            "signal": "{"
                            + "'Term': datum["
                            + orjson.dumps(specification.x).decode()
                            + "], "
                            + "'Association': datum["
                            + orjson.dumps(specification.y).decode()
                            + "]}"
                        },
                    }
                },
            }
        ],
        "config": {
            "range": {"category": COLORS},
            "title": {
                "color": "#f3efe6",
                "font": "sans-serif",
                "fontSize": 20,
                "anchor": "start",
                "offset": 24,
            },
        },
        "usermeta": {"mash.insights": result.provenance.model_dump(mode="json")},
    }
    if specification.title is not None:
        output["title"] = specification.title
    return output

"""Bounded native Vega word-cloud specifications with measured input weights."""

from __future__ import annotations

import math
from importlib.resources import files
from typing import TYPE_CHECKING

import orjson

from .analysis.models import AnalysisProvenance
from .errors import AnalyticsError
from .models import ChartSpec

if TYPE_CHECKING:
    from .result import QueryResult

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
    assert specification.y is not None
    names = [column.name for column in result.columns]
    if len(result.rows) > 25 or any(name.startswith("__mash_") for name in names):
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
    """Share adaptive sizing and explicit packing failure with browser charts.

    The grammar sizes the entire cloud against its longest label and total text
    area. Vega can still omit words during collision packing, so an incomplete
    cloud becomes a disclosed weight-ordered alternative with every input row.
    """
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
    output = orjson.loads(files(__package__).joinpath("wordcloud.json").read_bytes())
    output["data"][0]["values"] = values
    for signal in output["signals"]:
        if signal["name"] == "cloudTextField":
            signal["value"] = specification.x
        elif signal["name"] == "cloudWeightField":
            signal["value"] = specification.y
    output["usermeta"].update(
        {
            "mash.x": specification.x,
            "mash.y": specification.y,
            "mash.insights": result.provenance.model_dump(mode="json"),
        }
    )
    output["config"]["range"] = {"category": COLORS}
    if specification.color is not None:
        # Field references interpret punctuation as paths unless escaped.
        field = specification.color
        for character in ("\\", ".", "[", "]"):
            field = field.replace(character, "\\" + character)
        output["scales"].append(
            {
                "name": "theme",
                "type": "ordinal",
                "domain": specification.color_domain
                or {"data": "words", "field": field},
                "range": "category",
            }
        )
        color = (
            "scale('theme', datum[" + orjson.dumps(specification.color).decode() + "])"
        )
        for mark in output["marks"][:2]:
            mark["encode"]["update"]["fill"]["signal"] = (
                "datum.__mash_color || cloudColor || " + color
            )
    if specification.title is not None:
        output["title"] = specification.title
    return output

"""Validate chart fields and options before constructing a rendering grammar."""

from __future__ import annotations

import math
from decimal import Decimal, InvalidOperation
from typing import TYPE_CHECKING

from .errors import AnalyticsError
from .regions import validate_regions
from .vegalite import NUMERIC_TYPES
from .wordcloud import validate_wordcloud

if TYPE_CHECKING:
    from .models import ChartSpec
    from .result import QueryResult


def prepare_chart(result: QueryResult, spec: ChartSpec) -> QueryResult:
    """Convert exact PostgreSQL decimals for rendering, preserving query rows."""
    fields = {spec.x, spec.y, spec.x_end, spec.color, spec.facet, *(spec.tooltip or [])}
    decimal_indices = [
        index
        for index, column in enumerate(result.columns)
        if column.name in fields and column.type.startswith(("NUMERIC", "DECIMAL"))
    ]
    if decimal_indices:
        rows = [row.copy() for row in result.rows]
        for row in rows:
            for index in decimal_indices:
                value = row[index]
                if not isinstance(value, str):
                    continue
                try:
                    exact = Decimal(value)
                    number = float(exact)
                except (InvalidOperation, ValueError, OverflowError) as error:
                    raise AnalyticsError(
                        "invalid_chart", "Decimal chart values must be finite numbers."
                    ) from error
                if not math.isfinite(number) or (number == 0 and exact != 0):
                    raise AnalyticsError(
                        "invalid_chart",
                        "Decimal chart values exceed the renderer's numeric range.",
                    )
                row[index] = number
        result = result.model_copy(update={"rows": rows})
    validate_chart(result, spec)
    return result


def validate_chart(result: QueryResult, spec: ChartSpec) -> None:
    columns = {column.name: column for column in result.columns}
    if "__mash_row" in columns:
        raise AnalyticsError("invalid_chart", "Rename the reserved __mash_row column.")
    fields = [spec.x, *(spec.tooltip or [])]
    fields.extend(
        field
        for field in (spec.y, spec.x_end, spec.color, spec.facet)
        if field is not None
    )
    if any(field not in columns for field in fields):
        raise AnalyticsError("invalid_chart", "Chart fields must name result columns.")
    if spec.type != "histogram" and spec.y is None:
        raise AnalyticsError("invalid_chart", "This chart requires a y column.")
    if spec.type != "histogram" and (
        spec.bins is not None or spec.overflow or spec.normalize is not None
    ):
        raise AnalyticsError(
            "invalid_chart", "Binning and normalization require a histogram."
        )
    if spec.orientation == "horizontal" and spec.type not in {"bar", "stacked_bar"}:
        raise AnalyticsError(
            "invalid_chart", "Horizontal orientation requires a bar chart."
        )
    if spec.facet is not None:
        index = list(columns).index(spec.facet)
        if spec.type != "scatter" or len({row[index] for row in result.rows}) > 51:
            raise AnalyticsError(
                "invalid_chart", "Use at most 51 panels in a scatter chart."
            )
    if spec.type == "histogram":
        validate_histogram(result, spec)
    else:
        validate_axes(result, spec)
    if spec.type == "wordcloud":
        validate_wordcloud(result, spec)
    if spec.layout == "regions":
        validate_regions(result, spec)
    if spec.type in {"histogram", "pie", "donut"} and any(
        name.startswith("__mash_") for name in columns
    ):
        raise AnalyticsError(
            "invalid_chart", "This chart reserves __mash_ presentation fields."
        )
    numeric_indices = [
        index
        for index, column in enumerate(result.columns)
        if column.name in fields and column.type.startswith(NUMERIC_TYPES)
    ]
    for row in result.rows:
        for index in numeric_indices:
            value = row[index]
            if value is not None and (
                isinstance(value, bool)
                or not isinstance(value, (int, float))
                or not math.isfinite(value)
            ):
                raise AnalyticsError(
                    "invalid_chart", "Numeric chart values must be finite numbers."
                )


def validate_axes(result: QueryResult, spec: ChartSpec) -> None:
    columns = {column.name: column for column in result.columns}
    assert spec.y is not None
    if spec.type == "range_bar":
        if spec.x_end is None or any(
            not columns[field].type.startswith(("DATE", "TIMESTAMP"))
            for field in (spec.x, spec.x_end)
        ):
            raise AnalyticsError(
                "invalid_chart", "Range bars require temporal x and x_end columns."
            )
        if columns[spec.y].type.startswith((*NUMERIC_TYPES, "DATE", "TIMESTAMP")):
            raise AnalyticsError(
                "invalid_chart", "Range bars require a categorical y column."
            )
    elif spec.x_end is not None:
        raise AnalyticsError("invalid_chart", "x_end requires a range bar chart.")
    horizontal = spec.orientation == "horizontal"
    numeric_axis = spec.x if horizontal else spec.y
    if spec.type not in {"heatmap", "range_bar"} and not columns[
        numeric_axis
    ].type.startswith(NUMERIC_TYPES):
        raise AnalyticsError(
            "invalid_chart", f"The {'x' if horizontal else 'y'} column must be numeric."
        )
    if horizontal and columns[spec.y].type.startswith(NUMERIC_TYPES):
        raise AnalyticsError(
            "invalid_chart",
            "Horizontal bars require a categorical or temporal y column.",
        )
    if spec.type == "scatter" and not columns[spec.x].type.startswith(NUMERIC_TYPES):
        raise AnalyticsError("invalid_chart", "The scatter x column must be numeric.")
    if spec.type == "heatmap":
        if spec.color is None:
            raise AnalyticsError("invalid_chart", "A heatmap requires a color column.")
        if not columns[spec.color].type.startswith(NUMERIC_TYPES):
            raise AnalyticsError("invalid_chart", "Heatmap color must be numeric.")


def validate_histogram(result: QueryResult, spec: ChartSpec) -> None:
    column = next(column for column in result.columns if column.name == spec.x)
    if not column.type.startswith(NUMERIC_TYPES):
        raise AnalyticsError("invalid_chart", "The histogram x column must be numeric.")
    if spec.y is not None or spec.x_end is not None:
        raise AnalyticsError(
            "invalid_chart", "Histograms accept raw x observations and no y or x_end."
        )
    if spec.tooltip is not None:
        raise AnalyticsError(
            "invalid_chart",
            "Histograms generate tooltips from bin counts and coverage.",
        )
    if (
        spec.bins is None
        or any(not math.isfinite(value) for value in spec.bins)
        or any(
            left >= right for left, right in zip(spec.bins, spec.bins[1:], strict=False)
        )
    ):
        raise AnalyticsError(
            "invalid_chart", "Histogram bins must be finite, strictly increasing edges."
        )

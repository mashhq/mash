"""Check a chart hint against the result it describes; renderers draw it."""

from __future__ import annotations

import math
from decimal import Decimal, InvalidOperation
from typing import TYPE_CHECKING, TypeGuard

import orjson

from .errors import AnalyticsError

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


def validate_hint(result: QueryResult, spec: ChartSpec) -> None:
    """Refuse a hint no renderer could draw from these rows.

    Exact PostgreSQL decimals are checked as the floating-point values a chart
    would use; the result's own rows keep their exact values.
    """
    result = numeric_decimals(result, spec)
    validate_chart(result, spec)
    if spec.type == "histogram":
        validate_observations(result, spec)
    if spec.type in {"pie", "donut"}:
        validate_weights(result, spec)


def numeric_decimals(result: QueryResult, spec: ChartSpec) -> QueryResult:
    fields = {spec.x, spec.y, spec.x_end, spec.color, spec.facet, *(spec.tooltip or [])}
    decimal_indices = [
        index
        for index, column in enumerate(result.columns)
        if column.name in fields and column.type.startswith(("NUMERIC", "DECIMAL"))
    ]
    if not decimal_indices:
        return result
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
    return result.model_copy(update={"rows": rows})


def finite(value: object) -> TypeGuard[int | float]:
    return (
        not isinstance(value, bool)
        and isinstance(value, (int, float))
        and math.isfinite(value)
    )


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
            if value is not None and not finite(value):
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


def validate_observations(result: QueryResult, spec: ChartSpec) -> None:
    """Each observation falls in a bin; values outside need overflow bands."""
    assert spec.bins is not None
    edges = spec.bins
    names = [column.name for column in result.columns]
    x_index = names.index(spec.x)
    color_index = names.index(spec.color) if spec.color is not None else None
    groups: set[bytes] = set()
    observed = False
    for row in result.rows:
        groups.add(orjson.dumps(row[color_index] if color_index is not None else None))
        if len(groups) > 100:
            raise AnalyticsError(
                "invalid_chart", "Histograms support at most 100 color groups."
            )
        value = row[x_index]
        if value is None:
            continue
        if not finite(value):
            raise AnalyticsError(
                "invalid_chart",
                "Histogram observations must be finite numbers or null.",
            )
        if not spec.overflow and not edges[0] <= value <= edges[-1]:
            raise AnalyticsError(
                "invalid_chart",
                "Histogram values exceed the bin edges. Enable overflow or widen bins.",
            )
        observed = True
    if not observed:
        raise AnalyticsError(
            "invalid_chart", "A histogram needs at least one finite observation."
        )


def validate_weights(result: QueryResult, spec: ChartSpec) -> None:
    """One nonnegative weight per category, with a positive finite total."""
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
    weights: list[float] = []
    categories = set()
    for row in result.rows:
        weight = row[y_index]
        if not (finite(weight) and weight >= 0):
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


def validate_wordcloud(result: QueryResult, spec: ChartSpec) -> None:
    assert spec.y is not None
    names = [column.name for column in result.columns]
    if len(result.rows) > 25 or any(name.startswith("__mash_") for name in names):
        raise AnalyticsError(
            "invalid_chart",
            "Word clouds accept at most 25 rows "
            "and reserve __mash_ presentation fields.",
        )
    text_index, weight_index = names.index(spec.x), names.index(spec.y)
    for row in result.rows:
        text, weight = row[text_index], row[weight_index]
        if not (
            isinstance(text, str) and text.strip() and finite(weight) and weight > 0
        ):
            raise AnalyticsError(
                "invalid_chart",
                "Word clouds require text and positive finite numeric weights.",
            )


def validate_regions(result: QueryResult, spec: ChartSpec) -> None:
    assert spec.y is not None
    if spec.type != "scatter" or spec.color is None or spec.facet is not None:
        raise AnalyticsError(
            "invalid_chart", "Regions require a scatter chart, color and no facet."
        )
    names = [column.name for column in result.columns]
    color_index = names.index(spec.color)
    groups = {orjson.dumps(row[color_index]) for row in result.rows}
    if len(result.rows) > 10_000 or len(groups) > 51:
        raise AnalyticsError(
            "invalid_chart", "Regions support at most 10000 points and 51 groups."
        )
    if any(name.startswith("__mash_") for name in names):
        raise AnalyticsError("invalid_chart", "Regions reserve __mash_ fields.")
    coordinates = (names.index(spec.x), names.index(spec.y))
    if not all(finite(row[index]) for row in result.rows for index in coordinates):
        raise AnalyticsError(
            "invalid_chart", "Region coordinates must be finite numbers."
        )

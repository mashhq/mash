"""Materialized query results remain usable after the session closes."""

from __future__ import annotations

import csv
import io
from pathlib import Path
from typing import TYPE_CHECKING, Literal

import orjson
from pydantic import Field

from .analysis.models import AnalysisProvenance
from .errors import AnalyticsError
from .models import ChartSpec, Column, Provenance, Record, Scalar

if TYPE_CHECKING:
    from .chart import Chart


class QueryResult(Record):
    columns: list[Column]
    rows: list[list[Scalar]]
    truncated: bool = False
    provenance: Provenance | AnalysisProvenance
    visualization: ChartSpec | None = None
    vega_lite: dict | None = None
    vega: dict | None = None
    warnings: list[str] = Field(default_factory=list)

    def to_pandas(self):
        """Return a DataFrame. Install the optional `dataframes` extra first."""
        import pandas as pd

        return pd.DataFrame(self.rows, columns=[column.name for column in self.columns])

    def chart(
        self,
        *,
        kind: Literal[
            "bar",
            "line",
            "scatter",
            "heatmap",
            "stacked_bar",
            "stacked_area",
            "wordcloud",
            "range_bar",
            "pie",
            "donut",
            "histogram",
        ],
        x: str,
        y: str | None = None,
        x_end: str | None = None,
        color: str | None = None,
        color_domain: list[str] | None = None,
        title: str | None = None,
        facet: str | None = None,
        layout: Literal["regions"] | None = None,
        orientation: Literal["vertical", "horizontal"] = "vertical",
        tooltip: list[str] | None = None,
        bins: list[float] | None = None,
        overflow: bool = False,
        normalize: Literal["within_color"] | None = None,
        x_title: str | None = None,
        y_title: str | None = None,
    ) -> Chart:
        """Build a locally rendered chart with source provenance.

        Histograms accept raw numeric x observations and explicit increasing bin
        edges. Intervals include their lower edge; the final interval also includes
        its upper edge. Bins are equally spaced frequency bands. Overflow adds
        underflow and overflow bands. Missing values
        are disclosed in tooltips. Normalization uses each color group's finite
        observations. Pie and donut charts accept one nonnegative y weight per x.
        Horizontal bars use numeric x and categorical y. Tooltip fields name result
        columns; histograms generate count, denominator and missing-value tooltips.
        Exact decimal strings use floating-point values in charts. Query rows and
        CSV exports retain their exact values. Values outside the renderer's
        finite numeric range raise an error.
        """
        from .chart import Chart

        if (
            color_domain is None
            and self.visualization is not None
            and self.visualization.color == color
        ):
            color_domain = self.visualization.color_domain
        if facet is None and self.visualization is not None:
            facet = self.visualization.facet
        if (
            layout is None
            and facet is None
            and kind == "scatter"
            and color is not None
            and self.visualization is not None
            and self.visualization.color == color
        ):
            layout = self.visualization.layout
        return Chart(
            self,
            ChartSpec(
                type=kind,
                x=x,
                y=y,
                x_end=x_end,
                color=color,
                color_domain=color_domain,
                title=title,
                facet=facet,
                layout=layout,
                orientation=orientation,
                tooltip=tooltip,
                bins=bins,
                overflow=overflow,
                normalize=normalize,
                x_title=x_title,
                y_title=y_title,
            ),
        )

    def attach_chart(self) -> None:
        """Publish the same inline chart grammar used by Python exports."""
        from .chart import Chart

        if self.visualization is not None:
            specification = Chart(self, self.visualization).to_dict()
            self.vega_lite = None
            self.vega = None
            if specification["$schema"].endswith("/vega/v5.json"):
                self.vega = specification
            else:
                self.vega_lite = specification

    def to_csv(self) -> str:
        """Return RFC-style CSV. Null is an empty field."""
        output = io.StringIO(newline="")
        writer = csv.writer(output)
        writer.writerow(column.name for column in self.columns)
        writer.writerows(self.rows)
        return output.getvalue()

    def save_csv(self, path: str | Path) -> None:
        Path(path).write_text(self.to_csv(), encoding="utf-8")

    def enforce_byte_limit(self, maximum: int) -> None:
        """Trim rows after adding visualization metadata, retaining truthful status."""
        self.vega_lite = None
        self.vega = None
        size = len(orjson.dumps({"ok": True, "result": self.model_dump(mode="json")}))
        while size > maximum and self.rows:
            removed = self.rows.pop()
            size -= len(orjson.dumps(removed)) + 1
            self.truncated = True
        if (
            len(orjson.dumps({"ok": True, "result": self.model_dump(mode="json")}))
            > maximum
        ):
            raise AnalyticsError(
                "result_too_large", "Result metadata exceeds the byte limit."
            )
        self.attach_chart()
        if (
            len(orjson.dumps({"ok": True, "result": self.model_dump(mode="json")}))
            > maximum
        ):
            self.vega_lite = None
            self.vega = None

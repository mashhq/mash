"""One chart specification for notebooks and offline exports."""

from __future__ import annotations

from pathlib import Path
from typing import TYPE_CHECKING

from .chart_html import chart_html
from .chart_validation import prepare_chart
from .distributions import distribution_spec, histogram_rows, pie_rows
from .errors import AnalyticsError
from .export import png_metadata, svg_metadata
from .models import ChartSpec
from .regions import region_spec
from .render import render_chart
from .vegalite import chart_spec
from .wordcloud import wordcloud_spec

if TYPE_CHECKING:
    from .result import QueryResult


class Chart:
    def __init__(self, result: QueryResult, specification: ChartSpec):
        self.result = result
        self.specification = specification
        result = prepare_chart(result, specification)
        if specification.type == "histogram":
            histogram_rows(result, specification)
        if specification.type in {"pie", "donut"}:
            pie_rows(result, specification)

    def to_dict(self) -> dict:
        """Return a Vega or Vega-Lite specification with inline result data."""
        result = prepare_chart(self.result, self.specification)
        if self.specification.type in {"histogram", "pie", "donut"}:
            return distribution_spec(result, self.specification)
        if self.specification.type == "wordcloud":
            return wordcloud_spec(result, self.specification)
        if self.specification.layout == "regions":
            return region_spec(result, self.specification)
        return chart_spec(result, self.specification)

    def _repr_mimebundle_(self, include=None, exclude=None) -> dict:
        return {"image/svg+xml": self.to_svg()}

    def to_svg(self) -> str:
        specification = self.to_dict()
        svg = render_chart(
            specification,
            grammar="vega"
            if specification["$schema"].endswith("/vega/v5.json")
            else "vega-lite",
            format="svg",
        )
        return svg_metadata(svg.decode(), self.result.provenance)

    def to_png(self) -> bytes:
        specification = self.to_dict()
        png = render_chart(
            specification,
            grammar="vega"
            if specification["$schema"].endswith("/vega/v5.json")
            else "vega-lite",
            format="png",
        )
        return png_metadata(png, self.result.provenance)

    def to_html(self) -> str:
        """Return an offline interactive export fitted to the reader's viewport."""
        return chart_html(self.to_dict())

    def save(self, path: str | Path) -> None:
        """Export SVG, PNG or a self-contained interactive HTML document."""
        destination = Path(path)
        suffix = destination.suffix.lower()
        if suffix == ".png":
            destination.write_bytes(self.to_png())
        elif suffix == ".svg":
            destination.write_text(self.to_svg(), encoding="utf-8")
        elif suffix == ".html":
            destination.write_text(self.to_html(), encoding="utf-8")
        else:
            raise AnalyticsError(
                "invalid_export", "Choose an .svg, .png or .html file."
            )

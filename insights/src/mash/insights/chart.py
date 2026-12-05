"""One chart specification for notebooks and offline exports."""

from __future__ import annotations

from pathlib import Path
from typing import TYPE_CHECKING

import orjson
from vl_convert import vl_convert

from .errors import AnalyticsError
from .export import png_metadata, svg_metadata
from .models import ChartSpec
from .regions import region_spec, validate_regions
from .render import render_chart
from .vegalite import NUMERIC_TYPES, chart_spec
from .wordcloud import validate_wordcloud, wordcloud_spec

if TYPE_CHECKING:
    from .result import QueryResult


class Chart:
    def __init__(self, result: QueryResult, specification: ChartSpec):
        self.result = result
        self.specification = specification
        columns = {column.name: column for column in result.columns}
        if "__mash_row" in columns:
            raise AnalyticsError(
                "invalid_chart",
                "Rename the reserved __mash_row column before creating a chart.",
            )
        fields = [specification.x, specification.y]
        if specification.x_end is not None:
            fields.append(specification.x_end)
        if specification.color is not None:
            fields.append(specification.color)
        if specification.facet is not None:
            fields.append(specification.facet)
        if any(field not in columns for field in fields):
            raise AnalyticsError(
                "invalid_chart", "Chart fields must name result columns."
            )
        if specification.facet is not None:
            facet_index = list(columns).index(specification.facet)
            if (
                specification.type != "scatter"
                or len({row[facet_index] for row in result.rows}) > 51
            ):
                raise AnalyticsError(
                    "invalid_chart", "Use at most 51 panels in a scatter chart."
                )
        if specification.type == "heatmap" and specification.color is None:
            raise AnalyticsError("invalid_chart", "A heatmap requires a color column.")
        if specification.type == "range_bar":
            if specification.x_end is None or any(
                not columns[field].type.startswith(("DATE", "TIMESTAMP"))
                for field in (specification.x, specification.x_end)
            ):
                raise AnalyticsError(
                    "invalid_chart", "Range bars require temporal x and x_end columns."
                )
            if columns[specification.y].type.startswith(
                (*NUMERIC_TYPES, "DATE", "TIMESTAMP")
            ):
                raise AnalyticsError(
                    "invalid_chart", "Range bars require a categorical y column."
                )
        elif specification.x_end is not None:
            raise AnalyticsError("invalid_chart", "x_end requires a range bar chart.")
        if specification.type not in {"heatmap", "range_bar"} and not columns[
            specification.y
        ].type.startswith(NUMERIC_TYPES):
            raise AnalyticsError("invalid_chart", "The y column must be numeric.")
        if specification.type == "scatter" and not columns[
            specification.x
        ].type.startswith(NUMERIC_TYPES):
            raise AnalyticsError(
                "invalid_chart", "The scatter x column must be numeric."
            )
        if (
            specification.type == "heatmap"
            and specification.color is not None
            and not columns[specification.color].type.startswith(NUMERIC_TYPES)
        ):
            raise AnalyticsError("invalid_chart", "Heatmap color must be numeric.")
        if specification.type == "wordcloud":
            validate_wordcloud(result, specification)
        if specification.layout == "regions":
            validate_regions(result, specification)

    def to_dict(self) -> dict:
        """Return a Vega or Vega-Lite specification with inline result data."""
        if self.specification.type == "wordcloud":
            return wordcloud_spec(self.result, self.specification)
        if self.specification.layout == "regions":
            return region_spec(self.result, self.specification)
        return chart_spec(self.result, self.specification)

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
        # Escape HTML-sensitive characters before the spec is placed in a script.
        serialized = orjson.dumps(self.to_dict()).decode()
        serialized = (
            serialized.replace("<", "\\u003c")
            .replace(">", "\\u003e")
            .replace("&", "\\u0026")
        )
        bundle = vl_convert.javascript_bundle("window.vegaEmbed = vegaEmbed;").replace(
            "</script", "<\\/script"
        )
        return (
            '<!doctype html><html><head><meta charset="utf-8">'
            '<meta name="viewport" content="width=device-width, initial-scale=1">'
            "<title>Mash Insights</title>"
            "<style>body{margin:0;padding:24px;background:#141311;color:#f3efe6;"
            "font-family:system-ui}#chart{max-width:100%;overflow:auto}</style>"
            '</head><body><main id="chart" aria-label="Analytical chart"></main>'
            f'<script>{bundle}</script><script type="application/json" id="spec">'
            f"{serialized}</script><script>"
            'vegaEmbed("#chart",JSON.parse(document.getElementById("spec").textContent),'
            '{actions:false,renderer:"svg"});</script></body></html>'
        )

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

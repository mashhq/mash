"""One chart specification for notebooks and offline exports."""

from __future__ import annotations

from pathlib import Path
from typing import TYPE_CHECKING

import orjson
from vl_convert import vl_convert

from .analysis.models import AnalysisProvenance
from .errors import AnalyticsError
from .export import png_metadata, svg_metadata
from .models import ChartSpec
from .render import render_chart
from .wordcloud import validate_wordcloud, wordcloud_spec

if TYPE_CHECKING:
    from .result import QueryResult

NUMERIC_TYPES = (
    "INT",
    "BIGINT",
    "SMALLINT",
    "TINYINT",
    "HUGEINT",
    "UBIGINT",
    "DECIMAL",
    "DOUBLE",
    "FLOAT",
)
AGENT_LABELS = {
    "claude-code": "Claude Code",
    "codex": "Codex",
    "opencode": "OpenCode",
    "copilot": "GitHub Copilot",
    "cursor": "Cursor",
    "antigravity": "Antigravity",
}
AGENT_LABEL_EXPRESSION = (
    f"({orjson.dumps(AGENT_LABELS).decode()})[datum.label] || datum.label"
)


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
        if specification.color is not None:
            fields.append(specification.color)
        if any(field not in columns for field in fields):
            raise AnalyticsError(
                "invalid_chart", "Chart fields must name result columns."
            )
        if specification.type == "heatmap" and specification.color is None:
            raise AnalyticsError("invalid_chart", "A heatmap requires a color column.")
        if specification.type != "heatmap" and not columns[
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

    def to_dict(self) -> dict:
        """Return a Vega or Vega-Lite specification with inline result data."""
        if self.specification.type == "wordcloud":
            return wordcloud_spec(self.result, self.specification)
        columns = {column.name: column for column in self.result.columns}

        def encoding(field: str) -> dict:
            kind = "nominal"
            if columns[field].type.startswith(NUMERIC_TYPES):
                kind = "quantitative"
            elif columns[field].type.startswith(("DATE", "TIMESTAMP")):
                kind = "temporal"
            # Vega field access treats punctuation as paths unless escaped.
            escaped = (
                field.replace("\\", "\\\\")
                .replace(".", "\\.")
                .replace("[", "\\[")
                .replace("]", "\\]")
            )
            channel = {"field": escaped, "type": kind, "title": field}
            if kind == "temporal":
                channel["scale"] = {"type": "utc"}
            return channel

        spec = self.specification
        channels = {"x": encoding(spec.x), "y": encoding(spec.y)}
        temporal_bars = (
            spec.type in {"bar", "stacked_bar"} and channels["x"]["type"] == "temporal"
        )
        if temporal_bars:
            # Each SQL group gets a full-width band. Keep the original ISO value
            # as its key, including fractions finer than JavaScript dates retain.
            channels["x"]["type"] = "ordinal"
            channels["x"].pop("scale")
        for channel in channels.values():
            if channel["type"] in {"nominal", "ordinal"}:
                channel["sort"] = None
        if channels["x"]["type"] in {"nominal", "ordinal"}:
            channels["x"]["axis"] = {
                "labelAngle": 0,
                "labelOverlap": "greedy",
                "labelLimit": 160,
            }
        if temporal_bars:
            channels["x"]["axis"].update(
                labelLimit=260,
                labelLineHeight=16,
                labelExpr=(
                    "datum.value === null ? 'Missing' : "
                    r"test(/^\d{4}-\d{2}-\d{2}(?:T00:00:00(?:\.0+)?(?:Z|\+00:00)?)?$/, "
                    "datum.label) ? [slice(datum.label, 5, 10), "
                    "slice(datum.label, 0, 4)] : split(datum.label, 'T')"
                ),
            )
        if spec.color is not None:
            channels["color"] = encoding(spec.color)
            if channels["color"]["type"] == "nominal":
                channels["color"]["sort"] = None
                if spec.color_domain is not None:
                    channels["color"]["scale"] = {"domain": spec.color_domain}
            if temporal_bars and spec.color == spec.x:
                channels["color"] = {
                    "field": channels["x"]["field"],
                    "type": "nominal",
                    "sort": None,
                    "title": spec.color,
                }
        if spec.type == "bar":
            channels["y"]["stack"] = None
            if spec.color is not None and spec.color != spec.x:
                channels["xOffset"] = {"field": channels["color"]["field"]}
            elif spec.color == spec.x:
                channels["color"]["legend"] = None
                if channels["x"]["type"] in {"nominal", "ordinal"}:
                    channels["x"]["axis"]["labelAngle"] = -35
        mark = {
            "scatter": "point",
            "heatmap": "rect",
            "stacked_bar": "bar",
            "stacked_area": "area",
        }.get(spec.type, spec.type)
        result: dict = {
            "$schema": "https://vega.github.io/schema/vega-lite/v5.json",
            "width": 640,
            "height": 360,
            "data": {
                "values": [
                    {**dict(zip(columns, row, strict=True)), "__mash_row": index}
                    for index, row in enumerate(self.result.rows)
                ]
            },
            "mark": {"type": mark, "tooltip": True},
            "encoding": channels,
            "config": {
                "background": "#141311",
                "font": "sans-serif",
                "padding": 20,
                "view": {"stroke": None},
                "axis": {
                    "labelExpr": AGENT_LABEL_EXPRESSION,
                    "labelColor": "#e2ddd2",
                    "titleColor": "#f3efe6",
                    "gridColor": "#38352e",
                    "labelFontSize": 12,
                    "titleFontSize": 13,
                    "titlePadding": 16,
                    "domain": False,
                    "tickColor": "#38352e",
                },
                "legend": {
                    "labelExpr": AGENT_LABEL_EXPRESSION,
                    "labelColor": "#e2ddd2",
                    "titleColor": "#f3efe6",
                    "orient": "bottom",
                    "labelFontSize": 12,
                    "columns": 2,
                    "labelLimit": 280,
                },
                "title": {
                    "color": "#f3efe6",
                    "fontSize": 20,
                    "anchor": "start",
                    "offset": 24,
                },
                "line": {"strokeWidth": 2.5},
                "bar": {"cornerRadiusEnd": 3},
                "range": {
                    "category": [
                        "#f0be3c",
                        "#85b8cc",
                        "#bb9ad7",
                        "#83b398",
                        "#df9b7c",
                        "#cf9ab6",
                        "#c4c0af",
                        "#629da3",
                    ]
                },
                "mark": {"color": "#f0be3c"},
            },
            "usermeta": {
                "mash.insights": self.result.provenance.model_dump(mode="json")
            },
        }
        if spec.title is not None:
            result["title"] = spec.title
        if isinstance(self.result.provenance, AnalysisProvenance):
            unit = "Chat" if self.result.provenance.request.unit == "chat" else "Turn"
            titles = {
                "weighted_units": f"{unit} contribution",
                "unit_count": f"{unit}s",
                "label": None,
                "period": None,
            }
            for channel in channels.values():
                if channel.get("field") in titles:
                    channel["title"] = titles[channel["field"]]
        if (
            spec.type == "scatter"
            and isinstance(self.result.provenance, AnalysisProvenance)
            and self.result.provenance.operation == "clusters"
        ):
            channels["x"].update(axis=None, title=None)
            channels["y"].update(axis=None, title=None)
            result["mark"] = {
                **result["mark"],
                "filled": True,
                "size": 64,
                "opacity": 0.8,
            }
        return result

    def _repr_mimebundle_(self, include=None, exclude=None) -> dict:
        return {"image/svg+xml": self.to_svg()}

    def to_svg(self) -> str:
        svg = render_chart(
            self.to_dict(),
            grammar="vega" if self.specification.type == "wordcloud" else "vega-lite",
            format="svg",
        )
        return svg_metadata(svg.decode(), self.result.provenance)

    def to_png(self) -> bytes:
        png = render_chart(
            self.to_dict(),
            grammar="vega" if self.specification.type == "wordcloud" else "vega-lite",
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

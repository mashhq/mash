"""Mash's offline chart theme, expressed through Altair's schema types."""

import altair as alt
import orjson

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


def configuration() -> alt.Config:
    return alt.Config(
        background="#141311",
        font="sans-serif",
        padding=20,
        view=alt.ViewConfig(stroke=None),
        axis=alt.AxisConfig(
            labelExpr=AGENT_LABEL_EXPRESSION,
            labelColor="#e2ddd2",
            titleColor="#f3efe6",
            gridColor="#38352e",
            labelFontSize=12,
            titleFontSize=13,
            titlePadding=16,
            domain=False,
            tickColor="#38352e",
        ),
        legend=alt.LegendConfig(
            labelColor="#e2ddd2",
            titleColor="#f3efe6",
            orient="bottom",
            labelFontSize=12,
            columns=2,
            labelLimit=280,
        ),
        title=alt.TitleConfig(color="#f3efe6", fontSize=20, anchor="start", offset=24),
        line=alt.LineConfig(strokeWidth=2.5),
        bar=alt.BarConfig(cornerRadiusEnd=3),
        range=alt.RangeConfig(
            category=[
                "#f0be3c",
                "#85b8cc",
                "#bb9ad7",
                "#83b398",
                "#df9b7c",
                "#cf9ab6",
                "#c4c0af",
                "#629da3",
            ]
        ),
        mark=alt.MarkConfig(color="#f0be3c"),
    )

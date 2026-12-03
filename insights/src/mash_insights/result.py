"""Materialized query results remain usable after the session closes."""

from __future__ import annotations

import csv
import io
from pathlib import Path
from typing import TYPE_CHECKING, Literal

import orjson
from pydantic import Field

from .errors import AnalyticsError
from .models import ChartSpec, Column, Provenance, Record, Scalar

if TYPE_CHECKING:
    from .chart import Chart


class QueryResult(Record):
    columns: list[Column]
    rows: list[list[Scalar]]
    truncated: bool = False
    provenance: Provenance
    visualization: ChartSpec | None = None
    warnings: list[str] = Field(default_factory=list)

    def to_pandas(self):
        """Return a DataFrame. Install the optional `dataframes` extra first."""
        import pandas as pd

        return pd.DataFrame(self.rows, columns=[column.name for column in self.columns])

    def chart(
        self,
        *,
        kind: Literal["bar", "line", "scatter", "heatmap", "stacked_bar"],
        x: str,
        y: str,
        color: str | None = None,
        title: str | None = None,
    ) -> Chart:
        """Build a validated, locally rendered chart from this materialized result."""
        from .chart import Chart

        return Chart(self, ChartSpec(type=kind, x=x, y=y, color=color, title=title))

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
        size = len(orjson.dumps({"ok": True, "result": self.model_dump()}))
        while size > maximum and self.rows:
            removed = self.rows.pop()
            size -= len(orjson.dumps(removed)) + 1
            self.truncated = True
        if len(orjson.dumps({"ok": True, "result": self.model_dump()})) > maximum:
            raise AnalyticsError(
                "result_too_large", "Result metadata exceeds the byte limit."
            )

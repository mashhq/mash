"""Materialized query results remain usable after the session closes."""

from __future__ import annotations

import csv
import io
from pathlib import Path

import orjson
from pydantic import Field

from .analysis.models import AnalysisProvenance
from .errors import AnalyticsError
from .models import ChartSpec, Column, Provenance, Record, Scalar


class QueryResult(Record):
    """Typed rows with their provenance and, when one applies, a chart hint.

    `visualization` says which columns to draw and how; any renderer draws it,
    for example pandas from `to_pandas()`.
    """

    columns: list[Column]
    rows: list[list[Scalar]]
    truncated: bool = False
    provenance: Provenance | AnalysisProvenance
    visualization: ChartSpec | None = None
    warnings: list[str] = Field(default_factory=list)

    def to_pandas(self):
        """Return a DataFrame. Install the optional `dataframes` extra first."""
        import pandas as pd

        return pd.DataFrame(self.rows, columns=[column.name for column in self.columns])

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

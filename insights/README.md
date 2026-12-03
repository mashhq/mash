# Mash Insights

The Python SDK for Mash Insights provides read-only analytical SQL and charts
over Mash's canonical silver history. It obtains a typed snapshot from
`mash query --analytics-source`
and queries documented logical tables in an isolated in-memory DuckDB database.

## Install from this checkout

```sh
uv tool install ./insights
```

For notebook or script use, add the local package to your Python project.

```sh
uv add ./insights
```

## Query and chart

```python
import mash_insights

with mash_insights.connect() as mash:
    print(mash.tables())
    print(mash.describe("chats"))
    activity = mash.sql(
        """
        SELECT agent, count(*) AS conversations
        FROM chats
        WHERE started_at >= $since::TIMESTAMPTZ
        GROUP BY agent
        ORDER BY conversations DESC
        """,
        params={"since": "2026-01-01T00:00:00Z"},
    )

chart = activity.chart(kind="bar", x="agent", y="conversations")
chart.save("activity.svg")
chart.save("activity.png")
chart.save("activity.html")
activity.save_csv("activity.csv")
```

Charts display in notebooks, and HTML exports bundle their JavaScript for offline
use. Data and SQL provenance are embedded in chart exports. Exported files may
therefore contain sensitive history. Install the `dataframes` extra to use
`activity.to_pandas()`.

Bar and stacked-bar charts give each date or timestamp group a discrete position
in query order. Weekly aggregates display their actual week-start dates. Line
charts use elapsed time for spacing. Timestamp groups retain their full precision.

## Analytical contract

Version 1 exposes `sources`, `chats`, `messages`, `turns`, `memories`, and
`evidence`. Discover their columns with `describe`. Join conversation and message
identities using **both `source_id` and the relevant ID**. Timestamp columns are
UTC `TIMESTAMP WITH TIME ZONE`; missing timestamps remain SQL nulls. Counts
describe indexed history and carry each source's coverage status.

The logical contract is independent of silver's physical schema. Additive
columns can appear in version 1. Removing columns or changing their meaning or
type requires a new contract version.

Each connection holds a fixed snapshot. Open a new connection to read current
history. Materialized results remain usable after the connection closes.
Use `connect(shared=True)` for the configured shared node group.
For a custom installation, pass `config=`, `database=` or `executable=` to
`connect`; the Rust reader receives these paths directly as arguments.
Source revisions and snapshot identity accompany every result. Large integers
outside JavaScript's exact integer range and decimals are serialized as strings
to preserve precision. Nested, binary, interval, and non-finite result values
require an explicit SQL text cast.

Queries accept one SELECT statement. File and network access, extension loading,
Python replacement scans, and configuration changes are disabled. DuckDB has a
256 MB query-memory budget and two worker threads. `Limits` controls query time,
returned rows, and response bytes including provenance. A `threading.Event` passed as
`cancel_event` can cancel an active query. Truncated results are marked explicitly.

## Saved reports

The report API saves query definitions, date rules and chart settings. Results
stay in memory and are recomputed on refresh. The directory is chosen by the
calling application. Updates and deletion require the current report revision.

```python
from pathlib import Path
from mash_insights.reports import Definition, ReportStore, refresh_report

store = ReportStore(Path.home() / ".local" / "share" / "my-mash-reports")
saved = store.save(
    Definition(
        name="By agent",
        sql="""
    SELECT agent, count(*) AS conversations FROM chats GROUP BY agent
""",
    )
)
with mash_insights.connect() as mash:
    refreshed = refresh_report(store, saved, mash)
    print(refreshed.result)
```

Use `FixedPeriod(start=..., end=...)` or `RollingPeriod(days=...)` with a
definition's `period` and IANA `time_zone` to bind `$from` and `$to`. The end is
exclusive. `store.list()`, `store.get(id)`, `store.duplicate(id, revision, name)`
and `store.delete(id, revision)` manage the same definitions used by Insights.

## Process integration

The `mash-insights` executable and `python -m mash_insights` read one JSON request from
stdin and emit one JSON response. A schema request is `{"operation":"schema"}`.
A query request carries `operation`, `snapshot`, `sql`, optional `parameters`,
`limits`, and `chart`. Errors use `{"ok":false,"error":{"code":...,"message":...}}`.
The Python Pydantic models own the protocol schema.
Report requests use `operation="report"` with the snapshot and typed `request`
action. The host supplies storage through `--reports-dir PATH`; the JSON
request cannot choose a filesystem location.

## Development

```sh
uv sync --all-extras
uv run ruff check
uv run ruff format --check
uv run ty check
agent-test uv run --all-extras pytest
```

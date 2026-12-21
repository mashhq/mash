# Insights from SQL to chart

[Architecture](architecture.md) · [Insights user guide](../insights.md)

Follow an Explore query that groups messages by day and asks for a line chart.
SQL produces a day and count per row, chart settings map those columns to
axes, and the browser draws the line.

1. The dashboard's [`runInsight`](../../dashboard/src/lib/insights.ts) posts
   SQL, parameters, scope, limits and optional chart settings to
   `/api/insights/query`. The [dashboard route](../../crates/mash-dash/src/insights.rs)
   decodes the request and hands it to the [application core](../../app/core/insights.rs).
2. The core sends the query to `POST /v1/analytics/query`. The
   [service handler](../../crates/mash-server/src/analytics.rs) uses the caller's
   identity to determine which machines the request can read.
   [PostgreSQL execution](../../crates/mash-history/src/history/analytics/execution.rs)
   validates the statement, binds parameters and queries scoped logical views
   using the restricted analytics reader. It returns column types, rows,
   truncation status and provenance including source revisions and coverage.
3. If the request includes a chart, the core sends the result and chart
   settings to `POST /v1/analytics/runtime`. The
   [chart operation](../../crates/mash-server/src/insights/chart.rs) validates
   the mapping against the columns and rows and returns a renderer-neutral
   `visualization`. The core checks that the source revision is still current
   before returning the chart result. For a table-only query, the core
   returns the rows without calling the chart operation.
4. [`InsightResult.svelte`](../../dashboard/src/components/InsightResult.svelte)
   reads the chart hint, shapes the rows and passes points to
   [`ChartView.svelte`](../../dashboard/src/components/ChartView.svelte).
   The [MCP activity app](../../dashboard/src/mcpApp/Activity.svelte) adapts
   its own tool result to the same renderer.

The renderer uses LayerChart for standard plots. Word clouds use their own
[SVG layout](../../dashboard/src/lib/wordcloud.ts), and cluster maps compute
their [region boundaries](../../dashboard/src/lib/mapRegions.ts) in the browser.

When opening or refreshing a saved SQL chart, the
[report orchestration](../../app/core/insights/report_runtime.rs) asks the
service whether it needs to run the saved query. When it does, it uses the
same query path and checks the result's source revision before returning it.
For missing rows, start with the query parameters and PostgreSQL scope. If
the rows are correct and the chart looks wrong, trace the column mapping
through the chart operation and renderer.

---
name: analyze
description: Answer quantitative questions about indexed agent history with Mash Insights SQL, evidence and charts. Use /mash:analyze or ask for activity trends, counts by agent or project, repeated instructions, or a reproducible analysis of past chats.
---

# Analyze indexed agent history

Use Mash's `describe_analytics` and `query_analytics` tools when available.
Hosts may prefix tool names. Read live tool help and the analytical schema
before composing a query. Physical SQLite tables and provider files are outside
this analytical contract.

Turn the question into a measure, grouping, period and local or shared scope.
Use the requested time zone and make date bounds explicit. Choose a reasonable
period from context when omitted and state it with the result. Shared scope
covers published history in the configured group. Local and shared copies of
the same history must not be added together.

## Query and verify

Write one read-only SQL query over the documented views. Bind values through
parameters. Join identities using both `source_id` and the relevant chat,
message, turn or record ID. Inspect null dates and missing source coverage
before making claims about totals. Keep the query and its parameters so the
person can reproduce it.

Read `truncated`, warnings and provenance on every response. Increase a bounded
limit or aggregate in SQL if truncation prevents answering the question. Never
present returned-row counts as complete totals when rows were truncated.
Source coverage describes the indexed material available to this query.

For interpretations, inspect supporting canonical messages with `view` and
retain their machine and message identity. Exact repeated text is one explicit
method for finding repeated instructions. A semantic grouping requires the
person's permission to send selected excerpts to their configured model service.
Show which excerpts will be sent before running that optional analysis.

## Present the result

Use a chart when it makes the answer easier to understand. Specify the chart's
type and result-column names through `query_analytics`; the dashboard renders
that specification. For requested standalone files, the optional Mash Insights
Python SDK can export SVG, PNG, offline HTML and CSV from the same query.
Say when the host only exposes the chart specification and data.

Give a concise answer, the period and scope, and links to supporting messages
when reporting an interpretation. Counts measure recorded activity. Claims
about hours worked, productivity, successful fixes or benchmark improvements
need their own evidence. Keep unknown measurements unknown and compare only
compatible experiment conditions.

If the runtime is unavailable, report the tool's installation guidance. Leave
installation to an explicit setup request. The ordinary history tools can still
help with qualitative questions.

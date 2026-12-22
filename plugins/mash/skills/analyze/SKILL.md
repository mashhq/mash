---
name: analyze
description: Analyse indexed agent history with Mash Insights timelines, measures, annotations, themes, evidence and charts. Use /mash:analyze or ask what you worked on, how chats ended, where work got stuck, what choices you made, or how agent usage changed.
---

# Analyze indexed agent history

Start with the typed tool that answers the question. Hosts may prefix tool
names. Use live `help` for current parameters and examples.

- For “What have I been working on?” call `analyze_history` with
  `{"request":{"action":"project_timeline","project":"owner/project","days":30}}`.
  The project can be a key, a recorded folder or an exact name.
- For a cited catch-up, decisions or repeated failures, use `project_brief`,
  `decision_history` or `recurring_failures`.
- For counts, comparisons and charts, start with `describe_analytics_builder`,
  then use `query_analytics_builder`. The [worked queries](references/queries.md)
  cover prompts, agents, machines, model usage, response length and runtimes.

## Free-form questions

For a question that is not one measure ("What tech stacks do I lean
towards?", "Where did I get stuck this month?", "What steps do I go through
before a release?", "How much agent time went to tests last week?"), choose
tools directly and answer from their results in this conversation. Use
`recall_records` for saved decisions, `search` and `view` for dialogue, and
the builder for counts and groups.
Batch independent queries where supported and run independent lookups in
parallel. Read enough evidence to answer, then stop.

For tendencies, combine counts with representative original messages.
Search matches establish that something happened, not how often. Stored
annotations cover only the chats annotated; disclose missing or stale
coverage and distinguish annotation claims from original dialogue. Name a
proxy as a proxy. Cite the messages behind claims and use query results for
numbers. If the evidence is insufficient, say what remains unknown.
Answer about the person's tendencies only when asked; never score or compare
people. Normal read-only tools need no separate reading-budget approval;
follow any explicit approval requirement returned by a billable operation.

Turn the question into a measure, grouping, period and machine selection.
Use the requested time zone and make date bounds explicit. Choose a reasonable
period from context when omitted and state it with the result. Queries cover the
configured service's history. Use `nodes` to restrict the authorized machines.

## Query and verify

Choose named measures when their documented meaning matches the question.
Group by catalogue fields and put period, project and source selections in
`selection`. Its timestamps are inclusive-start, exclusive-end epoch
milliseconds. Use the key returned by `projects` to cover linked repositories
and checkouts, or an exact recorded folder to cover just that folder. Set
`nodes` for machine authorization scope. Compatible measures share a row
grain. Use custom aggregates for additional calculations, a
per-measure `filter` for different populations in one result, and `having` for
conditions on aggregate aliases. Inspect a new or complex request before running
it. Unknown names return validation guidance. Correct the request using the
catalogue and retain the corrected request with the result.

Read `result.truncated`, warnings and provenance on builder responses. Increase a bounded
limit or aggregate further if truncation prevents answering the question. Never
present returned-row counts as complete totals when rows were truncated.
Source coverage describes the indexed material available to this query.

For contributing conversations, repeat the builder request with `evidence` and
the relevant measure aliases. Compare source revisions before treating a later
lookup as support for an earlier result. Read the canonical messages when the
answer attributes a decision or explains a trend.

Use `timing_ms` to distinguish admission queue time from database execution.
Total includes server compilation and execution. Static `advice` describes
known query costs. Prefer stored metadata fields such as `dialogue_characters`
for lengths, and filter before grouping. Exact percentiles, text filters and
session windows can require more work. Keep the requested population and period
when addressing slow queries. Report measured timings and consult generated SQL
before drawing conclusions about the bottleneck.

For interpretations, inspect supporting canonical messages with `view` and
retain their machine and message identity. Exact repeated text is one explicit
method for finding repeated instructions. Optional model-assisted interpretation
requires permission to send selected excerpts to the person's configured model
service. Show which excerpts will be sent before running that analysis.

## Judgments about chats: annotations

Read stored notes on one chat with `annotate` action `chat`, or use
`project_brief` for a project. Use `annotate` action `topics` for the
annotation topic hierarchy and its coverage. The builder's `annotated_chats`,
`friction_moments`, and `choices_made` measures count records across chats.
Count choices by canonical subject where available. State annotation coverage
and read cited messages with `view` before attributing an outcome or choice.

When the chats the question needs are not annotated, say so and offer the
`annotate` tool, which stores notes every later question reuses, before
reading chats yourself. Start a run only when the person asked for annotation:
call `annotate` with `action` estimate (the default) and the selection,
show the person the chats, the model service's host, the tokens and the
approximate cost, and call `action` start with the estimate's `token` and the
same selection only after they agree. A run sends chats' dialogue to the
model service and spends their money; never start one to answer a question
by yourself. Follow it with `action` status; `enabled` false means the
service is not set up to annotate.

## Find themes and related conversations

Call `analyze_history` with `request.action = "stored_topics"` and the desired
selection. Read the stored hierarchy's labels, topic IDs, supporting turns,
freshness and coverage. State how many selected turns have compatible
classifications. When coverage is missing, use scoped `search` and `view`
for examples and describe them as examples. The read never builds a hierarchy.

To match categories supplied by the person, use `request.action = "topics"`
and nonempty `controls.categories`. Use the live schema for descriptions,
optional examples, similarity threshold and semantic focus. Local embeddings
can assign more than one category to a unit. Report matched and unclassified
counts, check the source messages, and retain the selection and source revision
for reproduction. Existing saved analyses keep their original methods.

## Present the result

For project milestones, read the timeline action's `started_at` and
`ended_at` spans. Group chats into themes only where the evidence supports it.
Use bars for observed ranges and label single-day evidence. A span can
include idle time. Confirm outcomes with their cited messages and state
missing coverage. For measured activity over time, group a builder measure
by a time bucket. For exact PR, issue and commit evidence use the reference
filters in `list_chats` or follow a cited change with `trace_change`.

Use a chart when it makes the answer easier to understand. Specify the chart's
type and result-column names through `query_analytics_builder`.
The result's `visualization` is a renderer-neutral hint: `type`, `x`, `y`,
`color` (the series; a heatmap's cell value), `title` and axis titles with
units. Draw it from the returned rows with the host's own charting, keeping
row order and stacking each `color` group for stacked kinds; the dashboard
draws the same hint. Mash returns no drawing or image; for an image file the
person can use the dashboard's chart export. Without a way to draw, give a
small table of the rows.

Give a concise answer, the period and scope, and links to supporting messages
when reporting an interpretation. Counts measure recorded activity. Claims
about hours worked, productivity, successful fixes or benchmark improvements
need their own evidence. Keep unknown measurements unknown and compare only
compatible experiment conditions.

If the service reports an unavailable model or stale index, use its readiness
guidance. The ordinary history tools can still help with qualitative questions.

## Advanced SQL

Use raw SQL only if the question needs an analytical read the typed tools
cannot express and this MCP connection offers `query_analytics`. Use
`describe_analytics`, bind values with `$name` and a `parameters` object,
scope the data before joining, and keep the query and parameters for
reproduction. Join identities on `source_id` and the relevant chat, message,
turn or record ID. Report coverage, warnings and truncation.

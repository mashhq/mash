---
name: analyze
description: Analyse indexed agent history with Mash Insights measures, query builder, SQL, annotations, themes, evidence and charts. Use /mash:analyze or ask for activity trends, agent or machine usage, model usage, response length, session durations, slow tools, how chats ended, where work got stuck, the person's design or technology choices, recurring subjects, groups of similar chats or a reproducible analysis of past chats.
---

# Analyze indexed agent history

Start with `describe_analytics_builder`. It lists measures, fields, units,
missing-data semantics and executable examples. Use `query_analytics_builder`
for structured queries and `inspect_analytics_query` to validate a request and
see its generated SQL and bound parameters. Hosts may prefix tool names.
Read live tool help before composing a request. The [worked queries](references/queries.md)
cover prompt share, agent–machine rankings, model usage, response length,
session distributions, slow tools, filtered custom aggregates and saved
memory: which agents save it, what changed each week and what needs review.

## Free-form questions

For a question that is not one measure ("What tech stacks do I lean
towards?", "Where did I get stuck this month?", "What steps do I go through
before a release?", "How much agent time went to tests last week?"), choose
tools directly and answer from their results in this conversation. Use
`recall_records` for saved decisions, `search` and `view` for dialogue, and
the builder or analytical queries for counts, annotation facts, chapter
notes and topics. There is no plan to submit or fixed order of operations.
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

For SQL outside the builder's vocabulary, use `describe_analytics` followed by
`query_analytics` over its versioned logical views. Bind values through parameters.
Join identities using both `source_id` and the relevant chat, message, turn or
record ID. Keep the SQL and parameters for reproduction. Saved memory is in
`memory_records` (every record, whatever its state), `memory_events` (each
change) and `memory_links`; `memories` holds only records whose evidence still
matches. How often each record is read is in `memory_reads`, and recalls that
found nothing in `memory_misses`.

Read `result.truncated`, warnings and provenance on builder responses. Read the
same fields at the top level for SQL responses. Increase a bounded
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

For questions that need a judgment about each chat (what the person set out
to do, how chats ended, where work got stuck, which design, technology or
process choices they made), read the annotations first, with SQL through
`query_analytics`: `annotations` has each chat's `goal`, `outcome`, `state`,
`latest` and `source`; `annotation_facts` has one row per claim (`facet`
goal, outcome, friction, choice or topic; a choice's `value` is its kind
and `subject` what it is about, a topic's `subject` a short phrase naming
what the chat was about), each with the `message_id` it cites. Claims of
`annotator_version` 2 name the chapter notes they rest on in `sources`
(`chapter_notes.item`); `chapter_notes` has each chapter's summary
sentences, friction and choices with their cited messages, and
`chat_summaries` each chat's summary sentence by sentence with the note items
it rests on. For what the person works on, read the topics their phrases
were grouped into: `topics` (one row per topic: `level` 0 for base topics,
`parent_id`, `title`, `top` for the broadest, `chats`), `chat_topics` (each
chat's topics at every level; count chats grouped by `topic_id` and `title`
at one level or where `top`) and `topic_phrases`; any selection's `topics`
takes topic IDs. Say how many chats' phrases are placed (`coverage` field
`topic_hierarchy`); `annotate` action `topics` lists them with how they
stand. For choices, count by canonical subject rather than spelling:
`subjects` (one row per thing, `variants` its spellings), `chat_subjects`
and `subject_mentions`; any selection's `subjects` takes subject IDs;
coverage field `subjects`. Read rows
where `latest` is true and `state` is `current`; rows with `source` `person`
are the person's own corrections and outrank the model's. The builder's
`annotated_chats`, `friction_moments` and `choices_made` measures count the
same rows. Always say how many of the selected chats are annotated (count
latest rows by `state`; chats with none are missing), and cite the messages
behind each claim, reading them with `view` before attributing anything.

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

For project activity over time, group a measure by a time bucket in
`query_analytics_builder`. Scope the project and period explicitly. Use
`query_analytics` over `references` for exact PR, issue and commit identifiers,
then read their cited messages. Confirm outcomes before presenting references
as releases or completed milestones. State periods with missing coverage.

Use a chart when it makes the answer easier to understand. Specify the chart's
type and result-column names through `query_analytics_builder` or `query_analytics`.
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

---
name: analyze
description: Analyse indexed agent history with Mash Insights measures, query builder, SQL, annotations, themes, evidence and charts, and answer free-form questions about it cheapest method first. Use /mash:analyze or ask for activity trends, agent or machine usage, model usage, response length, session durations, slow tools, how chats ended, where work got stuck, the person's design or technology choices, recurring subjects, groups of similar chats or a reproducible analysis of past chats.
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

## Free-form questions: cheapest method first

For a question that is not one measure ("What tech stacks do I lean
towards?", "Where did I get stuck this month?", "What steps do I go through
before a release?", "How much agent time went to tests last week?"), split it
into the evidence it needs and get each piece from the cheapest rung that can
supply it:

0. saved memory records;
1. SQL and builder measures over the analytics views, including stored
   annotations (`annotation_facts`), chapter notes and topics;
2. grouping similar phrases and finding steps that recur in order;
3. your reading of what those steps found: cited claims, largest groups
   first, combined into the answer with nothing added;
4. reading the chats themselves, only after the person approves a budget;
   a search finds what happened, never how often;
5. saying what history does not record.

For tendencies, count first (`tally`, `topics`, a measure), then read the
largest groups. For how often, count over annotations, or test a random
sample and give the range.

`ask_history` does this through Mash's own checked steps: call it with the
question alone for the ladder and example plans, then with the question, a
scope and a plan. A plan starts with an interpretation (what will be counted
or read) and an outcome: answer, with other readings as alternatives; clarify,
only when readings differ in method or cost; or unanswerable, with the reason
and nearer questions. Put dates, projects, agents and machines the question
names in slots; Mash resolves them. Name what no step expresses in
`not_modelled` rather than writing SQL. The tool returns the answer header
(show it with your answer, with its estimate of the reading left to do),
each step's items (each citing a message), figures, groups and patterns. Write the answer from those: numbers only from
figures, a cited message behind every claim about the person, a proxy named
as a proxy, and the coverage stated. A `read_chats` or `read_search` step
answers with `pending`, a budget: show it to the person and repeat the call
with `approved` set to its token only if they agree. When the person asks,
`save` keeps the question's method (never its answer), and `wrong` records
that an answer was wrong. Answer about the person's tendencies only when they
ask, cite it, scope it, and never score or compare people.

Turn the question into a measure, grouping, period and machine selection.
Use the requested time zone and make date bounds explicit. Choose a reasonable
period from context when omitted and state it with the result. Queries cover the
configured service's history. Use `nodes` to restrict the authorized machines.

## Query and verify

Choose named measures when their documented meaning matches the question.
Group by catalogue fields and put period, project and source selections in
`selection`. Its timestamps are inclusive-start, exclusive-end epoch
milliseconds. Set `nodes` for machine authorization scope. Compatible measures
share a row grain. Use custom aggregates for additional calculations, a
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

Use `analyze_history` for local topic modelling and clustering. Preview the
selection, then request `topics` for overlapping recurring subjects or `clusters`
for groups of related items. Use chats as the unit across conversations and
turns to examine a conversation in detail. Keep source-qualified identities
when narrowing to selected chats or turns. Date filters apply to messages.
Use the person's messages by default and include assistant dialogue when the
question calls for it. Tool payloads are excluded.

Choose a fixed topic count and seed, record them with the answer, and check
the returned labels against supporting chats. Automatic clustering may leave
items ungrouped. Fixed-count clustering assigns every usable item. Both run
locally without an API key. Clustering, semantic focus and supplied categories
require the installed embedding model.
Keep missing-model installation behind an explicit setup request.

Use typed `controls` from live tool help to refine the analysis. Keep input
exclusions and label-only exclusions explicit. Canonical subagent exclusion uses
provider markers. Repeated-passage cleanup can remove text inherited by chat
forks as well as instructions. Inspect the reported changes and supporting
messages before attributing a theme to the person's own requests.

Use qualification controls for minimum distinct supporting chats, UTC days or
projects. State the association threshold used to count support. A semantic
focus compares selected units with a description using local embeddings.
Supplied categories use named descriptions and optional examples, allow multiple
matches and preserve unmatched items as unclassified. Category scores are cosine
similarities. Report counts of matching items and inspect their evidence.

Report sampled, empty, unusable, focus-excluded, unclassified and unknown-time
coverage. Request a smaller
scope or an explicit seeded sample when a budget is exceeded. Theme weights
from discovery are mixtures of subjects. Describe their meaning when showing percentages.
Two-dimensional cluster maps use a projection, so proximity is approximate.
Inspect supporting members before naming a group or explaining a trend.
Retain the algorithm, selection, seed and provenance for reproduction.
Compare reruns only against identical source identities and revisions, including
memory revisions. Preserve weak results and exclusion reasons in the account.

## Present the result

For project phases over time, request topic analysis with the optional
`timeline` controls from live help. Prefer turns so changes within long chats
can appear on the timeline. Scope the request to the project and period, then
inspect the returned phase bands and their source unit indices. The same theme
can recur and phases can overlap. Change markers show shifts in the leading
theme. Read the supporting messages before attributing a decision, release or
completed milestone to a marker. Explain exclusions and periods with no
analysed conversations. Keep edited labels with the saved presentation.

The Python SDK also supports `mash.project_timeline(...)` and
`themes.project_timeline(...)`, with source-linked evidence; its `table()`
returns the phases with a `range_bar` hint. Include the interval and support thresholds with reproducible results.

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

If the runtime is unavailable, report the tool's installation guidance. Leave
installation to an explicit setup request. The ordinary history tools can still
help with qualitative questions.

# Mash Insights

The Python SDK provides read-only analytical SQL, numerical analysis and charts
over Mash's canonical history. SQL runs directly in the Mash service's PostgreSQL
database. The SDK uses your Mash configuration and authenticated CLI connection.
Python receives bounded results for charts and selected records for numerical
analysis.

## Install from this checkout

```sh
uv tool install ./insights
```

For notebook or script use, add the local package to your Python project.

```sh
uv add ./insights
```

## Query and chart

Build an analytical request from the service's shared measures and fields.

```python
from mash import insights

with insights.connect() as mash:
    catalog = mash.builder_catalog()
    print([(measure.name, measure.description) for measure in catalog.measures])
    report = (
        mash.query()
        .measure("prompts")
        .group_by("agent", "machine")
        .between("2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z")
        .order_by("prompts", descending=True)
    )
    print(report.inspect().query.sql)
    activity = report.run()

activity.to_pandas().pivot(
    index="agent", columns="machine", values="prompts"
).plot.bar()
activity.save_csv("prompts.csv")
print(activity.metadata.timing_ms)
```

The service compiles the request and executes it against the authenticated
selection. `builder_catalog()` describes available measures, fields, row grains,
operations, units, missing values and example requests. `inspect()` returns
the compiled logical SQL, parameters, resolved measures and static advice.
Each fluent method returns an independent builder, so a base query can be reused.

For custom PostgreSQL SQL, use `sql` with named parameters.

```python
from mash import insights

with insights.connect() as mash:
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

activity.to_pandas().plot.bar(x="agent", y="conversations")
activity.save_csv("activity.csv")
```

The SDK returns data, not pictures: draw a result with any library (pandas
plotting needs `matplotlib`). For an image file, chart the query in the
dashboard's **Explore** and use its **SVG** or **PNG** button. Results and CSV
files may contain sensitive history. Install the `dataframes` extra to use
`activity.to_pandas()`.

### Custom aggregations and filters

Choose a row grain for generic aggregations. The supported grains are `chats`,
`messages`, `turns`, `tool_calls` and `sessions`. Named measures infer their grain.
Multiple measures in a request must have compatible grains. Grouping by chat
metadata uses source-qualified identities in the service.

```python
from mash.insights import Comparison, Limits

with insights.connect() as mash:
    result = (
        mash.query("messages")
        .aggregate("count", alias="messages")
        .aggregate(
            "count",
            alias="assistant_messages",
            where=Comparison(op="eq", field="role", value="assistant"),
        )
        .group_by("agent", "machine")
        .ratio("assistant_percent", "assistant_messages", "messages", scale=100)
        .having(Comparison(op="gte", field="messages", value=10))
        .order_by("assistant_percent", descending=True)
        .limit(20)
        .run(limits=Limits(max_rows=20, timeout_ms=10_000))
    )
```

`aggregate` accepts `count`, `count_distinct`, `sum`, `mean`, `min`, `max` and
`percentile`. Supply a field for operations other than row count, and a
`percentile` between zero and one for that operation. For example,
`.aggregate("percentile", "dialogue_characters", alias="p90", percentile=0.9)`
requests an exact percentile. Distinct identity fields use their source-qualified
keys. Each measure or aggregate can have its own `where` predicate.

`.where(predicate)` filters the population shared by every aggregate.
`Comparison` supports `eq`, `ne`, `lt`, `lte`, `gt` and `gte`. `Membership` accepts
`in` or `not_in` and a list of scalar values. `NullCheck` accepts `is_null` or
`is_not_null`. `Contains(field="dialogue_text", value="literal text")` performs literal
substring matching, with `case_sensitive=True` available. Compose these predicates
with `all_of`, `any_of` and `negate`. A comparison never matches a row whose field
is missing: `ne`, `not_in` and `negate` leave those rows out too, so add
`any_of(..., NullCheck(op="is_null", field=...))` to keep them.

`.having(predicate)` filters aggregate aliases. `.ratio` divides two aggregate
aliases and returns null for a zero denominator. For a percentage of all groups,
use `.share("prompt_percent", "prompts", scale=100)`. Its denominator is the sum
of the named aggregate after `having` filters and before sorting or top-N limits.
`.limit(n)` keeps the first `n` rows in the requested order. When more rows
matched, `result.metadata.advice` includes `limit_reached`; `result.truncated`
reports only the `max_rows` and `max_bytes` caps.
`.calculate` accepts typed `AliasExpression`, `TotalExpression`,
`LiteralExpression` and nested `BinaryExpression` values for addition,
subtraction, multiplication and division. Generic aggregates preserve PostgreSQL
numeric types and exact string encoding.

Use `.time_bucket("created_at", "day", alias="day", timezone="Europe/Berlin")`
for calendar grouping in an IANA time zone. Supported buckets are `day`, `week`
and `month`. `.between(start, end)` accepts timezone-aware ISO strings or Python
datetimes, with inclusive start and exclusive end. `.scope(AnalysisScope(...))`
intersects further source, project, agent, chat or turn selections with the
session's selection. Repeated selections continue to narrow the request.

Session distributions can use `.measure("sessions").session(idle_minutes=30)`
with `.duration_bins("elapsed_minutes", [0, 5, 15, 30, 60, 120, 240], alias="bin")`.
Use 2–32 increasing integer boundaries starting at zero. The service returns
`bin_start` and `bin_end` columns. `activity_sessions()` returns
the individual session rows described below. `.select(...)` chooses detail fields
or the final column order for aggregate queries.

`.evidence("measure_alias", limit=100)` requests contributing conversations,
with a limit from 1 to 1,000.
Compare its result revision with the original result before treating it as
supporting evidence. Each request reads its own committed service state.

Builder results support the same chart hints, CSV exports and data frames as
SQL results. `result.metadata` provides separate builder advice and server timings
in milliseconds. Queue time measures analytical admission. Database time includes
connection acquisition, query preparation, decoding and transaction cleanup.
Total time includes compilation. Static advice identifies potentially costly
operations. These timings describe the completed request. Report serialization
retains the ordinary query-result format.

## Analytical contract

Version 1 exposes `sources`, `chats`, `messages`, `turns`, `tool_calls`, `memories`,
`evidence`, `memory_records`, `memory_events` and `memory_links` (the last
three through the service), the service's log of history reads, `usage`
and `usage_results`, and the reads of saved memory it holds, `memory_reads`
and `memory_misses`. Discover their columns with `describe`. Join conversation and message
identities using **both `source_id` and the relevant ID**. Timestamp columns are
UTC `TIMESTAMP WITH TIME ZONE`; missing timestamps remain SQL nulls. Counts
describe indexed history and carry each source's coverage status.

`chats.node` and `messages.node` identify the machine that supplied each row.
Use them directly for machine filters and grouping. `source_id` continues to
qualify chat, message and turn identities, and `sources` supplies revision and
coverage details.

The logical contract is independent of history's physical schema. Additive
columns can appear in version 1. Removing columns or changing their meaning or
type requires a new contract version.

`messages.model_id` holds an observed response model when recorded by the agent.
`requested_model_id` preserves a separately recorded request. Older messages may
have neither. Model-only metadata does not change the message's dialogue role.
`chats.is_subagent` exposes the canonical subagent flag. `chats.started` is
`interactive`, `headless` or `unknown`, and `chats.started_via` keeps the
agent's own name for the start (Codex `source`, Claude Code `entrypoint`).

`messages.dialogue_characters` counts Unicode characters in the masked
`dialogue_text`, including its visible NUL representation. `has_dialogue` is
equivalent to `btrim(dialogue_text) <> ''`. These write-maintained scalar fields
let counts and verbosity queries avoid reading and decompressing transcript text.
`messages.content_fingerprint` is an opaque hash of the message's stored
content: it changes exactly when the content does, so a query can tell whether
messages changed without reading their text. For example, `SELECT avg(dialogue_characters) FROM messages WHERE role =
'assistant' AND has_dialogue` computes average response length.

`memories` lists the current revision of each memory record whose quoted
evidence still matches, with the saving chat's `agent`, the `machine` that
saved it, its `state` and its `review`. `memory_records` lists every record
that has not been forgotten, whatever its state or evidence: `evidence_current`
is the condition `memories` applies, `conflicted` marks an active
contradiction, `ended_at` is when a superseded or withdrawn record stopped
applying (a successor's effective time, else its first save; a withdrawal's
revision time), and `chat_id` and `agent` name the chat whose message the
first revision cites, its first endorsement before other evidence. Text
columns (`body`, `rationale`, `project`) are masked as stored. `memory_events`
has one row per change: `saved`, `revised`, `accepted`, `superseded`,
`withdrawn`, `confirmed` and `linked`, with `related_id` naming the other record
of a supersession or a link's target. `memory_links` lists supersedes, supports
and contradicts links; `linked_at` is null for support and contradiction links
made before schema 28. A selection keeps the records saved in its chats.

`memory_reviews` has one row per review of a live record: `action` (`keep`,
`withdraw`, `holds`, `both_hold`, `still_holds`), `via` (`dashboard` or
`agent`), `reviewer_machine`, `related_id` for the other record of a pair and
`related_machine` for the machine holding it (another one for a pair that may
conflict), and `applies`, true while the reviewed revision is the record's
current one.
`memory_records.state` and `review` are what the owner wrote;
`effective_state` and `effective_review` apply the reviews of the current
revision, and `review_action` and `reviewed_at` are the latest of them.
A reflection's memory rows (`MemoryRows`) carry the effective state and
review, and a record withdrawn by review ends at that review's time.

`memory_reads` has one row per answered read and live record it named: a
recall, a list or a lookup, from the usage log and so only as far back as the
log is kept. Join `memory_records` on `(source_id, record_id) = (source_id,
id)`; `machine` holds the record and `node` asked. `tool` is `session_start`
or `file_hint` (the plugin's hook showed the record unasked, so `asked` is
false), `recall`, `list_records`, `get_record` or `dashboard`. `opened` is
true when the same calling chat later looked the record up or viewed a
message one of its revisions cites. `chat_id` is the chat the read was made
from, when the agent named its session and that chat is indexed, and `agent`
that chat's agent, else the calling program's name. `memory_misses` has one
row per recall that returned nothing, with the `scope_kind` and `project` it
named and `queried` for whether it carried words. Neither view has the words;
`(usage_source_id, usage_id)` joins `usage` on `(source_id, id)` for the rest
of the event. Both show reads the selected machines made of records the
selected machines hold, within the selected period, and leave out reads of
forgotten records and reads made from forgotten chats.

`tool_calls` contains source-qualified tool activities, their call/result message
IDs, names and native kinds, pairing status, and explicit runtime evidence.
The tool row's `id` identifies activity within its selected dataset. Use the source-qualified call and
result message IDs when comparing evidence across different selections.
`duration_ms` is a nonnegative millisecond count. `started_at` and `completed_at`
are UTC timestamps. `duration_source` distinguishes a provider's recorded duration
from an explicit execution-boundary pair, and `duration_message_id` identifies the
message supplying the selected measurement. `duration_status` is `measured`,
`derived`, `missing` or `ambiguous`. A message gap never becomes a measured
runtime: where the agent recorded none, the gap between the call's and the
result's messages is reported as `derived` with `duration_source`
`message_boundaries`, an upper bound that includes any wait between them.
`started_at` is the calling message's time where no execution time was recorded.

Pairing status is `paired`, `call_only`, `result_only` or `ambiguous`. A single
provider item can carry a measured execution without a separate result message.
Result-only rows have unknown call-owned names and kinds. When selecting from an
explicit dataset, removing one endpoint recomputes timing from the remaining
endpoint's execution record. Previously ambiguous pairing stays ambiguous because
the reduced dataset cannot establish the missing ancestry. Nested endpoint
records support this operation and are omitted from the flat SQL view.

Each operation reads current service history and returns its source revision and
coverage. Materialized results remain usable after the connection closes.
Use `connect(nodes=["laptop", "workstation"])` to select machines, or omit `nodes`
for the configured group. `mash.revision()` checks the current revisions without
transferring history. `mash.dataset()` returns selected canonical records for your
own numerical analysis.

Use `connect(scope=AnalysisScope(...), exclude_subagents=True)` to constrain SQL
and numerical analysis. Scope dates select message timestamps in `[start, end)`.
Undated messages are excluded when a date bound is present, and
`provenance.excluded_undated_messages` records their count. Lists and timezone-aware
ISO strings are accepted by `AnalysisScope`. Operation-specific numerical filters
intersect the session filters.

Selected datasets retain matching message roles and the original bounds of their
chats and turns. Memories require selected valid evidence. `provenance.scope`
retains the selection, and source coverage describes the indexed source.

`activity_sessions(idle_minutes=30)` returns a `QueryResult` containing contiguous
dated events within each source-qualified chat. Gaps strictly greater than the
threshold create another session. Duration is the first-to-last event span,
and one-event sessions have zero duration. The output includes `source_id`,
`chat_id`, `session_number`, `started_at`, `ended_at`, `elapsed_minutes`,
`message_count`, `agent`, `project` and the source node's `machine` label.
Missing event times are excluded with a warning. A connection's date boundaries
clip activity; original chat and turn bounds remain available in their views.

For a custom installation, pass `config=` or `executable=` to `connect`.
Source revisions accompany every result. Large integers outside JavaScript's
exact integer range and decimals are serialized as strings to preserve precision.
Nested, binary, interval and non-finite result values require an explicit SQL text
cast.

For decimal aggregates used as chart coordinates, cast the plotted value to
`DOUBLE PRECISION`, for example `avg(duration_ms)::DOUBLE PRECISION`.

Queries accept one read-only SELECT statement. The service validates SQL and
parameters and bounds database work and returned data. `Limits` controls query
time, returned rows and response bytes including provenance. Pass a
`threading.Event` as `cancel_event` to cancel the SDK's active request. Truncated
results are marked explicitly. Service errors propagate to the caller.

## Saved reports

The report API saves query definitions, date rules and chart settings. Results
stay in memory and are recomputed on refresh. The directory is chosen by the
calling application. Updates and deletion require the current report revision.

For scoped SQL reports, set `Definition.selection` to the query's
`provenance.scope`. Refresh reads that selection again and validates it before
publishing the result. Themes keep their selection in `AnalysisOptions`.

```python
from pathlib import Path
from mash.insights.reports import Definition, ReportStore, refresh_report

store = ReportStore(Path.home() / ".local" / "share" / "my-mash-reports")
saved = store.save(
    Definition(
        name="By agent",
        sql="""
    SELECT agent, count(*) AS conversations FROM chats GROUP BY agent
""",
    )
)
with insights.connect() as mash:
    refreshed = refresh_report(store, saved, mash)
    print(refreshed.result)
```

Use `FixedPeriod(start=..., end=...)` or `RollingPeriod(days=...)` with a
definition's `period` and IANA `time_zone` to bind `$from` and `$to`. The end is
exclusive. `store.list()`, `store.get(id)`, `store.duplicate(id, revision, name)`
and `store.delete(id, revision)` manage the same definitions used by Insights.

## Themes and related chats

NMF and LDA fitting has been retired. Their historical options and saved results
remain readable, but attempting to fit or refresh either method returns an
explicit retirement error. An absent algorithm in an old definition still means
NMF; it is never reinterpreted as another method. Preview remains model-free.
The separately selected BERTopic path and supplied categories remain available
while the shared stored-topic consumer is being integrated.

```python
from datetime import UTC, datetime
from mash import insights

scope = insights.AnalysisScope(start=datetime(2026, 11, 1, tzinfo=UTC))
with insights.connect() as mash:
    preview = mash.preview_analysis(scope=scope)
    print(preview.coverage)
    themes = mash.topics(
        scope=scope,
        topic_count=6,
        seed=42,
        controls=insights.AnalysisControls(topic_algorithm="bertopic"),
    )

weekly = themes.timeline(interval="week").to_pandas()
weekly.pivot_table(
    index="period", columns="label", values="assigned_units", fill_value=0
).plot.area()
examples = themes.members(themes.topics[0].id, limit=20)
cloud = themes.wordcloud(themes.topics[0].id)  # terms, weights and a hint
```

### Semantic themes with BERTopic

Install the optional `bertopic` extra in the environment running Insights.
The runtime installation command is in the
[Insights guide](../docs/insights.md#use-a-local-runtime-instead). For an SDK project, use
`uv add '/path/to/mash/insights[bertopic]'`.

```python
from mash import insights

with insights.connect() as mash:
    semantic_themes = mash.topics(
        topic_count="auto",
        controls=insights.AnalysisControls(topic_algorithm="bertopic"),
        embeddings=insights.LocalEmbeddings(),
        seed=42,
    )

print(semantic_themes.score_kind)  # assignment
print(len(semantic_themes.unclassified))
weekly = semantic_themes.timeline().to_pandas()
weekly.pivot_table(
    index="period", columns="label", values="matched_units", fill_value=0
).plot.area()
```

BERTopic receives canonical local embeddings from Mash's installed model.
Install missing model assets explicitly with `mash models install`. Fitting uses
the supplied vectors and runs offline. The optional package includes BERTopic's
required Torch dependency. This checkout's uv configuration selects CPU Torch on
Linux and Windows.

Automatic topic counts use seeded UMAP with five dimensions, cosine distance,
up to 15 neighbours and random initialization, followed by scikit-learn HDBSCAN.
The default `min_cluster_size=5` and `min_samples=3` can be set through
`AnalysisControls`. Automatic fitting needs at least five usable units and enough
units for both density settings, with at least two distinct embeddings. It can
return zero themes, with all units
unclassified. A fixed integer `topic_count` uses seeded KMeans on full embeddings
and assigns every usable unit. The count cannot exceed distinct embeddings.

BERTopic returns `score_kind="assignment"` and binary `topic_weights` of zero or
one. Summaries use integer `matched_units` and `weighted_units=None`. Chart counts
describe assigned units. Word clouds use measured class-based TF-IDF terms.
Supporting examples are ranked by proximity to the group's mean embedding.
Unassigned units and members of themes excluded by qualification appear in
`unclassified`. Supplying categories takes precedence over the topic algorithm
and returns the existing cosine-similarity results.

### Scope and related chats

`unit="chat"` combines selected messages from each chat. `unit="turn"` analyses
individual turns. `text="user"` includes your messages. `text="dialogue"` also
includes assistant messages. Both exclude tool payloads and use canonical masked
text. Date bounds apply to message timestamps, with inclusive start and exclusive
end, and require time zones. Unknown-time exclusions appear in coverage.

Scopes can select `chats=(ChatRef(source_id=..., chat_id=...), ...)` or
`turns=(TurnRef(source_id=..., chat_id=..., turn_id=...), ...)`. Turns require
`unit="turn"`. All supplied filters intersect, including `projects`, `agents`
and `sources`. An empty explicit selection is empty. Source-qualified references
preserve separate copies across machines. Unknown references return an error.

```python
with insights.connect() as mash:
    groups = mash.clusters(
        unit="turn",
        scope=insights.AnalysisScope(
            chats=(insights.ChatRef(source_id="local-source", chat_id="chat-id"),)
        ),
        text="dialogue",
        group_count="auto",
        seed=42,
    )

points = groups.map().to_pandas()
points.plot.scatter(x="x", y="y", c=points["cluster_id"].astype("category").cat.codes)
ungrouped = groups.members(None, limit=20)
```

Clustering computes local embeddings through Mash's installed model. Run
`mash models install` explicitly if those assets are missing. It uses no model
API key. `LocalEmbeddings(device="cpu")` requests CPU execution. Automatic
grouping uses HDBSCAN on normalized embeddings, with a minimum group size and
minimum samples of five, reduced to the selection size for smaller selections.
It can leave every item ungrouped. An integer `group_count` uses seeded KMeans
and assigns every usable item. Counts above the distinct vectors are rejected.
Automatic results above 50 groups ask for a narrower selection or a fixed count.
Fresh SDK calls with omitted controls use UMAP for the map. Explicit controls
can select UMAP, PCA or t-SNE independently of membership. Effective parameters
are recorded in `provenance.algorithm`, with the method, seed and fitting status
in `projection`. `map(layout="groups")` arranges chats in compact, coloured
regions on one chart. Displayed positions communicate group membership.
`map()` uses the semantic projection to show approximate similarities.
Both views preserve the source identities and original projection coordinates
in their underlying rows.

To try semantic density grouping, pass
`controls=insights.AnalysisControls(cluster_algorithm="semantic", projection="umap")`.
This experimental option applies five-dimensional UMAP before HDBSCAN. It needs
at least five usable items with varying embeddings. Smaller or identical inputs
remain ungrouped with a recorded reason. Group membership can vary with the seed,
so inspect the supporting conversations when evaluating its results.

Long units use consecutive windows of up to 512 Unicode characters, split further
when they exceed 254 model tokens. Token-weighted pooling combines their normalized
embeddings and normalizes the final vector. The recorded recipe identifies this
processing, and the input fingerprint covers the complete selected text.

Fixed topic and group counts are bounded from 1 to 50. Automatic BERTopic
results above 50 themes require a narrower
selection or a larger minimum group size.
Topic labels come from keywords. The result records software versions, algorithm,
seed, selection, source revisions and embedding recipe. Seeds support repeatable
runs within that environment. Keyword extraction uses Unicode words and bigrams
with scikit-learn's English stopword list. BERTopic also preserves Unicode word
tokenization. Interpretation quality depends on language, writing style, corpus
size and the installed embedding model's language coverage for semantic methods.
Repeated instructions and subagent prompts can appear as themes when they are
part of the selected dialogue. The controls below refine those inputs explicitly.

Each topic's `terms` contains up to 25 words or phrases with measured
within-theme association weights, ordered from strongest to weakest. Each weight
is normalized across the full theme vocabulary, so
the retained terms can sum to less than one. Older materialized results have an
empty `terms` list until the analysis is rerun.
`wordcloud(topic_id)` returns these measured associations as a normal result:
`term`, `weight` and `topic_id` rows with a `wordcloud` hint. Word placement is
the renderer's and can vary with fonts. Older results with missing term weights
ask you to rerun the analysis when requesting a word cloud.

`AnalysisLimits` defaults to 10,000 units, 8 MB of selected text, 120 seconds and
1 MB of response data. Budget overflow asks you to narrow the selection or set
an explicit `sample_size`. Sampling is seeded and reported in coverage. It never
extrapolates sampled counts. Native fits run in killable workers. Pass a
`threading.Event` as `cancel_event` to cancel topics or clustering. The deadline
covers selected source reading, embedding and fitting. A complete source read
for SQL has its separate existing 120-second limit.
The installed-model boundary caps combined analytical units and guidance texts
at 10,000 texts and 8 MB even when a caller raises general analytical limits.
Focus descriptions and category descriptions/examples consume this budget too.

`members(..., cursor=...)` pages evidence. `table()` returns a normal result
with a chart hint. Topic timelines count each unit in every period containing selected
dialogue, so timeline totals can exceed summary totals. Periods, project
timeline bins and qualification days are calendar days in the request's
`time_zone` (an IANA name such as `"Europe/Berlin"`, passed to `topics`,
`clusters` or `project_timeline`), and UTC days without one. Results include exclusion
counts and source coverage. Analysis provenance records the operation directly.

Saved definitions can use `analysis=insights.AnalysisOptions(action="topics", ...)`
in place of `sql`. `refresh_report` runs either
kind through the SDK. Rolling periods resolve when refreshed. Saved files contain
definitions only, and refresh recomputes from current history. A caller-owned
dataset, CSV file or exported chart remains a copy after source history is
forgotten.

### Typed analysis controls

Pass `controls=insights.AnalysisControls(...)` to `topics`, `clusters` or
`preview_analysis`. Explicit `AnalysisControls()` retains the original auto/PCA
defaults, including when reading older saved definitions. Omit controls from
`clusters()` to use the original grouping dispatch and a UMAP display. The
request and saved definition retain every effective control.

| Field | Behavior |
| --- | --- |
| `topic_algorithm` | Explicit `bertopic`; historical `nmf`/`lda` decode but cannot fit |
| `cluster_algorithm` | `semantic` uses UMAP5 then HDBSCAN. `auto` preserves the original `group_count` dispatch. Full-embedding `hdbscan` and `kmeans` are also available. |
| `min_cluster_size`, `min_samples` | HDBSCAN controls for automatic related-chat grouping and automatic BERTopic themes |
| `projection` | `umap`, `pca` or `tsne`, with unchanged memberships |
| `exclude_subagents` | Uses the canonical provider marker |
| `exclude_repeated_paragraphs` | Removes whitespace-normalized paragraphs of at least 80 characters found in three distinct selected chats, before sampling |
| `exclude_runtime_notices` | Removes complete standalone `side-sessions-event` notices from analytical text, preserving quoted, fenced and incomplete examples |
| `acknowledgement_mode` | `keep` by default, `exclude` removes standalone acknowledgements, `context` borrows the preceding selected substantive turn for turn analysis |
| `exclude_terms`, `exclude_paths` | Transform analysis input while preserving canonical sources |
| `label_exclude_terms`, `label_exclude_paths` | Filter extracted terms without changing fitting or memberships |
| `keyword_diversity` | Lexical keyword diversity from `0` to `1`, default `0`. Higher values favor terms with different tokens while retaining their measured weights |
| `qualification` | `TopicQualification(min_units=1, min_chats=1, min_days=0, min_projects=0, min_weight=0)` |
| `focus` | Optional `SemanticFocus(description=..., min_similarity=...)` |
| `categories` | List of `AnalysisCategory(id=..., name=..., description=..., examples=...)` |
| `category_threshold` | Minimum category cosine similarity, default `0.35` |

Semantic grouping and explicit HDBSCAN require `group_count="auto"`. Explicit
KMeans requires an integer group count and rejects density controls. Exclusion terms are literal,
case-insensitive words or phrases matched at word boundaries. Repeated-passage
matching preserves case and punctuation. Preparation reports removed occurrences
and affected units in `preparation_changes`.
`preparation_changes.runtime_notices` counts removed notices. Runtime-notice
cleanup defaults to `False` and preserves the canonical messages and their links.

Semantic focus embeds its description using the units' local model and recipe.
It filters units before fitting, preserving excluded references and scores in
`focus_excluded`. Preparation previews precede this semantic filtering.

Nonempty categories select supplied-category mode for `topics`. Each category
description and example is embedded separately. Their normalized vectors are
averaged with equal weight and normalized into a centroid. An item can match
multiple categories. `score_kind="cosine_similarity"` identifies these scores.
Category summaries have `weighted_units=None` and use `matched_units` in charts.
Unmatched members appear in `unclassified`.

Qualification counts distinct `(source_id, chat_id)` pairs, days and known
project strings among members with positive scores at least `min_weight`.
`min_units` counts individual chats or turns, so turn analysis can require several
supporting turns within one conversation.
For categories the effective threshold is the greater of `min_weight` and
`category_threshold`. Each topic reports its counts, status and failure reasons
in `qualification`. All topics and original scores remain available, including
excluded topics. Surviving mixture weights are never renormalized.
`members(topic_id, qualifying_only=False)` also exposes weaker associations.

`other_summary()` reports disjoint modelled counts for qualified, below-support
and unassigned units, alongside separate upstream filtering and focus exclusions.
`other_members(reason="all", limit=20)` pages the modelled Other units. Choose
`reason="acknowledgement_excluded"` or `reason="focus_excluded"` for those source
references. The summary identifies missing coverage in historical results.

Historical NMF results retain a unit with zero topic weights when its reconstruction improves on
zero by at most float64 relative precision. These units appear under
`other_members(reason="unassigned")`, retain their source references and contribute
zero topic support to phases. Supported units have mixture weights summing to one.
The recorded algorithm includes `nmf-zero-baseline-eps-v1` for this rule.
Refreshing an NMF or LDA definition is refused; reading its saved result does not refit it.
Opening an `on_open` definition for either retired method reads the definition
without fitting; its saved refresh setting is preserved.

`merge(topic_ids, label="Reviewed theme")` returns a derived result with new run
identity, requalified support, regenerated charts and recorded merge provenance.
Mixture weights are summed, assignments are united and supplied-category scores
use their maximum. Merged word weights aggregate the stored terms, weighted by
topic support. Their `term_basis` is `merged_stored_terms`. Historical results
need complete project evidence when a merge must meet `min_projects`.
Supported saved report definitions refit their original analysis options on refresh.
Reapply reviewed merges to each refreshed result using its current topic IDs.
See [curating topics in Python](../docs/themes.md#curate-topics-in-python) for examples.

For historical NMF and LDA themes, `representative_units` records up to three eligible
examples by cosine similarity between each document's vocabulary vector and
the fitted topic component. This reduces the prominence of short messages
whose small amount of evidence happens to belong mostly to one theme. Supplied
categories select examples by their embedding similarity. The dashboard uses
these references for its first supporting examples. `members()` keeps descending
topic-score order, and representative selection preserves mixture weights,
qualification counts and result signatures.

`AnalysisPresentation(show_ungrouped=True, show_excluded=False, labels=...)`
controls charts. A `DisplayLabel(signature=..., label=...)` applies only to the
matching result signature. `result.with_presentation(presentation)` returns a
copy with regenerated chart results and preserved measured summaries and
memberships. Its chart helpers retain that styling after serialization. Pass an explicit
`presentation=AnalysisPresentation()` to a helper to restore default styling.
Discovered-result signatures round weights to ten decimal places to tolerate
numerical serialization noise. Reported scores retain full precision.
Save presentation in `Definition.analysis_presentation` to retain it on refresh.
Each chart result records its display settings in `provenance.presentation`,
including signature-bound names, visibility choices and word colors, for the
renderer to apply.
Set `wordcloud_color_mode="multicolor"` to cycle through the chart palette.
Use `word_colors=[WordColor(term="search", color="#85b8cc")]` to assign a
color to an exact displayed word or phrase. Overrides take precedence in both
single-color and multicolor modes. Colors are decorative. Word sizes continue
to show measured association. Overrides accept up to 100 unique, case-sensitive
terms of 1–200 characters and six-digit hexadecimal colors.
The [Themes guide](../docs/themes.md#analyse-with-python) has worked examples.

## Chart hints

A result's `visualization` (`ChartSpec`) is the renderer-neutral chart
contract, the same in the SDK and over MCP: the chart type and which columns
are `x`, `y` and `color` (the series, or a heatmap's cell value), with an
optional title and axis titles carrying units. Renderers draw rows in their
returned order and stack each color group for stacked kinds; the dashboard
draws every kind from it, and the SDK draws none. Each topic's word-cloud
result is also available in `themes.charts[f"wordcloud:{topic_id}"]`.

```python
v = result.visualization
result.to_pandas().pivot(index=v.x, columns=v.color, values=v.y).plot.bar(stacked=True)
```

Kinds are bars, stacked bars, lines, stacked areas, scatter plots, heatmaps,
range bars, pies, donuts, histograms and word clouds. Mash checks a hint
against its rows before returning it: every named column exists, numeric axes
hold finite numbers, histogram bins are increasing edges that hold every
observation, pie weights are nonnegative with one row per category, and word
clouds have at most 25 rows of nonempty text with positive weights.

## Process integration

The `mash-insights` executable and `python -m mash.insights` read one JSON request from
stdin and emit one JSON response. A schema request is `{"operation":"schema"}`.
The worker accepts chart requests containing a materialized `result` and a
`chart` hint, which it checks against the rows and attaches,
and numerical requests containing `dataset` and analysis `request`. Errors use
`{"ok":false,"error":{"code":...,"message":...}}`. The Python Pydantic models own
this process schema.

The SDK sends typed requests through `mash query --insights-request`. SQL, schema,
source selection and revision requests reach the service. Report requests resolve
saved definitions before the host obtains their query result or numerical dataset.
The worker receives those results with the resolved definition revision, checks
that they match, and returns them. The host supplies report storage through
`--reports-dir PATH`.

## Development

```sh
uv sync --all-extras
uv run ruff check
uv run ruff format --check
uv run ty check
agent-test uv run --all-extras pytest
```

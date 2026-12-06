# One Mash service with PostgreSQL history

PostgreSQL is the implemented service foundation. A bounded `pg_duckdb` evaluation
found compatibility failures and slower execution for its tested month aggregate.
Native query simplification has improved machine aggregates through the existing
protected views and reduced turn-selection cost. The combined implementation has
passed functional, browser, operational and bounded concurrent-load checks.
The final load measurement records substantial tail latency under four readers.
The user prioritizes a PostgreSQL HTAP deployment and has reopened
analytical-extension selection. The implementation merge is held while that
evaluation proceeds. Production cutover requires the source inventory and
rollback procedure below.
The user's December 5 requirement makes
database-managed multi-table transactions mandatory.

## Decision and scope

Mash will use one service-owned PostgreSQL history database and one derived
Qdrant search index. Every client uses the authenticated Mash HTTP API. The
service can run on loopback for one machine or on another machine for several
clients. A loopback installation works without external networking after its
dependencies and any selected models are installed.

This is the implementation specification for the user-approved replacement of
local silver, local gold and SQLite canonical storage. Delivery is tracked in
Beads epic `mash-4cph`. The existing implementation remains authoritative until
each affected entry point is converted and verified.

The product vocabulary is **Mash server**, **history database**, **search index**,
**machines**, **server connection**, and **upload status**. Machine selection
filters a single history source. Remove local/shared destination switches,
published-copy selection and peer-dashboard history federation.

Radical simplification is a completion requirement. Remove superseded stores,
configuration, runtime branches, generated queries, helpers, fixtures and
documentation as their replacements become usable. Maintain one production
storage implementation. Run the existing-history migration with one-off operator
tooling outside the shipped product and its dependency graph.

## Analytical acceleration plan

Keep canonical writes, source reconciliation, memory edits, forgetting, receipts
and revision changes inside PostgreSQL transactions. The database supplies atomic
commit, isolation, rollback and crash recovery. Client upload queues retain their
delivery role, with each receipt committed alongside its canonical changes.

The earlier ClickHouse-owned canonical-store experiment exposed the cost of
application-managed publication, pending-write journals, generation selection
and delayed-write cleanup. That candidate has been retired under the transaction
requirement. Its private benchmarks and prototype evidence support architectural
comparison.

`pg_duckdb` was the first extension evaluated. It can execute analytical reads
over existing PostgreSQL tables using DuckDB's vectorized engine. Canonical data
continues to reside in PostgreSQL. Read performance still depends on the physical
tables, query shape and extension support. The extension's native DuckDB table
features are outside this proposed deployment. [Official project](https://github.com/duckdb/pg_duckdb)

### Active extension evaluation

The December 6 review broadens candidate selection beyond the tested
`pg_duckdb` release. Native PostgreSQL is the measured baseline. Its completed
functional and operational checks remain evidence for the service foundation.
The analytical executor remains under evaluation in `mash-27aq`.

ParadeDB's current `pg_search` adds columnar index execution for supported SQL
aggregates and joins. Index changes participate in PostgreSQL transactions.
The first fixture pins ParadeDB 0.27.1 and PostgreSQL 17 in a fresh container
with 4 GiB memory, two CPUs and disk-backed storage. Current documentation can
describe later behavior, so the installed release determines the tested
capabilities. [Architecture](https://www.paradedb.com/docs/concepts/architecture),
[transaction guarantees](https://www.paradedb.com/docs/concepts/guarantees),
[pinned release](https://github.com/paradedb/paradedb/releases/tag/v0.27.1)

The completed fixture passed its atomic multi-table, rollback, repeatable-read
and protected-query authorization cases. Five protected month metadata queries
took 605–1,351 ms median with ParadeDB and 276–489 ms with native PostgreSQL
at matched 32 MiB workspace. Their plans retained PostgreSQL aggregation.
Indexing a stored subagent boolean preserved results and left the limiting
lower-join predicates in place. A separate actual aggregate-scan test reproduced
incorrect `AVG(bigint)` values, including inputs `1,2,2`. Disabling aggregate
pushdown restored native values. Further protected COUNT/SUM formulations remain
untested. These results cover the pinned release and compact metadata fixture.
[Aggregate precision issue](https://github.com/paradedb/paradedb/issues/7235)

The broader review also covers current PostgreSQL columnar extensions and
database-managed analytical mirrors. Evaluate their SQL coverage, transaction
and freshness semantics, update/delete behavior, supported packages and recovery
procedures against the same service requirements. Existing `pg_duckdb` results
apply to their recorded version, layout and query shapes.

TimescaleDB Hypercore 2.32.2 is the user's preferred active candidate. Its hybrid
row and columnar storage supports PostgreSQL transactions and mutable compressed data.
The bounded fixture uses a compact message-metadata projection inside the same
database. The canonical heap schema stores identities, nullable provider
timestamps and foreign keys. Projection writes and source revisions
commit in the same PostgreSQL transaction. [Hypercore reference](https://www.tigerdata.com/docs/reference/timescaledb/hypercore)

The month comparison used the same 443 chats and 436,367 messages as the ParadeDB
fixture, with matching ordered source hashes. Its frozen interval runs from
November 5 at 13:00 UTC through December 5 at 13:00 UTC, end exclusive. Hypercore
passed exact-result, protected-authorization, commit, rollback and
logical-forgetting checks. Ten alternating paired repetitions produced these
query medians, with all 80 exact-result hashes matching. The selective projection
retains indexed heap lookups for chat membership.

| Query | Native PostgreSQL | Selective Hypercore projection |
| --- | ---: | ---: |
| Model counts | 265 ms | 165 ms |
| Prompt counts joined to chats | 216 ms | 42 ms |
| Day buckets | 301 ms | 282 ms |
| Median dialogue length | 303 ms | 235 ms |

These timings cover SQL execution and result transfer through the protected
reader. The measured month was fully compressed. Model grouping produced one
Unknown bucket because this frozen source lacks model attribution.

A separate paired test left the latest seven days in rowstore, including 30,158
older rows in the overlapping seven-day chunk. The month contained 367,558
compressed rows and 68,809 rowstore rows. All 96 week/month comparisons matched
exactly across six repetitions per query and storage layout. Its month medians
were 262/194 ms for model counts, 100/50 ms for prompt counts, 390/288 ms for day
buckets and 329/266 ms for median dialogue length, ordered heap/Hypercore. The
corresponding Hypercore week medians were 52, 71, 74 and 56 ms over 38,651 messages.
The week day-bucket query took 62 ms on the paired heap baseline.
Use each run's paired heap measurement for comparison because native timings
also varied between runs. The new native prompt plan uses a hash semi join where
the earlier saved follow-up plan used a repeatedly scanned nested loop. The
cause of that plan change is unresolved. This fixture measures the mixed storage
layout after conversion. Automatic policy scheduling and concurrent conversion
require separate operational checks.

A bounded load test used four clients with two queries admitted concurrently and
a synthetic 64-row writer targeting ten transactions per second. All 160 frozen
query hashes and 160 separate committed-state checks passed. Observed throughput
was 3.85 heap and 4.66 Hypercore requests per second, including the additional
state-check overhead. Writer p95 was 12.32 and 12.64 ms respectively. Hypercore ran
second and saw fewer block reads, so order and cache effects limit the throughput
comparison. Both arms maintained the projection and therefore measured equal
write work. Additional maintenance cost against the shipped heap-only writer
still requires measurement.

Full SDK requests, real text, turns/tools, long-chat replacement and recovery
require verification. The projection adds duplicate metadata and maintenance
work. The source review identifies one set-based insertion after turn/tool
derivation in `finish_chat`, within the existing PostgreSQL transaction, as the
smallest integration candidate. A foreign key to canonical chats could supply
deletion cascades for replacement and forgetting. Compressed-chunk cascade
behavior and every production mutation entry point require regression checks.

Evaluate credible PostgreSQL HTAP layouts and query adaptations against exact
answers, database-enforced authorization, ordinary transaction behavior and the
complete analytical catalogue under concurrent ingestion. The user's December 6
fallback is PostgreSQL plus PeerDB replication into ClickHouse, conditional on
analytical extensions failing to deliver acceptable performance. PostgreSQL
would retain canonical transactions in that design. Its asynchronous replica
would require an explicit freshness and deletion-visibility contract. ClickHouse
publishes a reference stack for this arrangement. [Reference stack](https://github.com/ClickHouse/postgres-clickhouse-stack)

### Completed pg_duckdb feasibility checkpoint

The December 5 fixture used PostgreSQL 18 and `pg_duckdb` 1.2.2, pinned to the
official container digest, with 4 GiB memory and two CPUs. Mash's existing
authorization views, JSONB scope helpers and composite JSON result wrapper
triggered fallback to PostgreSQL. A private adaptation used native row-level
security, masked column grants, scalar scope parameters and scalar JSON output.

That adaptation offloaded a month prompt-count query over 443 chats and 436,367
messages. All fourteen requests matched the frozen source result, covering
9,311 prompts from six agents. Six repeated requests per engine measured a
median of 51 ms in native PostgreSQL and 288 ms with DuckDB execution. The measured
request included authorization, a repeatable-read transaction, scalar output and
cleanup. Service transport, provenance, warnings and concurrent readers require
separate measurements. The fixture held a masked month projection, so the complete
canonical layout also requires a controlled comparison.

The extension reproduced a parallel-scan failure under the private authorization
policy. Disabling PostgreSQL scan workers made that bounded test pass. Reused
scope CTEs also caused planning failures. Integer division and an explicit integer
cast produced different values across engines, and scalar JSON changed float and
timestamp representations. These results prevent transparent integration into
Mash's accepted PostgreSQL SQL contract. Ordinary forced execution can still fall
back to PostgreSQL. [Planner implementation](https://github.com/duckdb/pg_duckdb/blob/v1.2.2/src/pgduckdb_hooks.cpp), [arithmetic issue](https://github.com/duckdb/pg_duckdb/issues/1098)

The current implementation uses native PostgreSQL execution. Its query
comparisons use the real schema-17 rehearsal database and retain the existing
restricted reader and authorization views. Measure provenance, warnings and
query execution separately. Verify exact results before extending a successful
change to the full catalogue.
The 51 ms fixture result establishes performance only for its measured selective
aggregate.

The subsequent real-history comparison retained Mash's complete scope SQL,
authorization views, source provenance, undated counts and warnings. Exposing
the existing message machine identifier as `messages.node` and removing the
redundant sources join reduced the scalar agent-by-machine request from
2.22–2.57 seconds to 369–423 ms across two repetitions. Results and supporting
metadata matched exactly. These measurements cover the complete SQL transaction.

The implementation appends `node` to the version-1 logical chats and messages
columns. Built-in queries and working-session analysis use that field while
preserving source-qualified identity joins. Memory queries whose evidence may
lack a joined chat retain the sources join. Existing dialogue predicates and
saved SQL are preserved. This change uses the contract's additive-column policy
and requires no storage or authorization migration.

A subsequent SDK checkpoint ran all nine catalogue queries over week, month and
full-history scopes twice, through the real HTTP service. All 54 requests matched
the preceding schema-17 answers, column types, source revisions, scope, coverage,
undated counts and warnings. Agent-by-machine requests improved as follows.

| Scope | Previous SDK range | SDK range with direct machine columns |
| --- | --- | --- |
| Month | 2.34–2.43 seconds | 454–505 ms |
| Full history | 11.18–13.98 seconds | 563–687 ms |

The working-session SDK method returned 109 week-scoped rows in 608 ms and matched
its previous source-join formulation. Those two-repetition measurements preceded
the prepared-plan, turn-selection and fixed-catalogue changes below.

Two subsequent changes preserve the native transaction and authorization
boundaries. Analytical sessions now select a custom prepared plan for each scope.
The reused-connection regression executes eight changing machine/date selections,
verifies eight custom plans and zero generic plans, and checks that rollback
restores the connection's ordinary settings and removes its authorization.

Turn selection now qualifies the chat once and checks protected message membership
through the physical turn key. The database's same-chat foreign key supports this
simplification. Two full-history probes measured 457–531 ms for the query and
489–588 ms including provenance and warning checks. These database-path probes
preceded the complete SDK checkpoint. Focused
PostgreSQL regressions cover empty and null selections, duplicate IDs across
machines, metadata filters, date bounds, undated messages and selected turns.

The fixed session-duration catalogue query groups by machine and chat identity.
The fixed PostgreSQL-mention query includes the existing `has_dialogue` flag
before its unchanged literal text predicate. Complete catalogue comparisons
preserve the frozen answers. These changes apply to the measured catalogue.
User-provided SQL retains its submitted semantics.

The combined-build four-reader HTTP regression recorded 148 complete committed-state observations
while ingestion, source correction, competing memory edits and forgetting ran.
Every reader overlapped mutation requests, with four reader requests outstanding
at peak. It also checks late upload completion and repeated deletion. The test
observes client request intervals. Database execution overlap is unobserved.
The service's ordinary two-query admission limit remains in effect.

### Combined functional acceptance

The December 6 stable gate passed all 1,251 main Rust tests, documentation tests,
Clippy and installation/deployment fixtures. All 66 disposable PostgreSQL
contracts passed, including authorization, cancellation, memory conflicts,
archive admission, NUL preservation and migration restart by a non-superuser
database owner. The 387 Python tests and 562 frontend tests passed, with frontend
lint, unused-code checks, type checking and build.

All 41 distinct authenticated service cases have passing evidence. Forty passed
in the complete group. The 10,001-message exact-search fixture exceeded the
default 60-second test limit and passed in 66.186 seconds under the existing
120-second CI profile, with zero retries. The owned lifecycle case covers graceful
restart, process/database SIGKILL, quiescent backup/restore, deliberate Qdrant
loss and search replay, including forgotten-history preservation.

Two independently configured clients completed native ingestion, cross-machine
queries, search, transcript reads and export on internal-only Docker networks.
Both clients recovered after the stack restarted with retained volumes. The
service and clients lacked an external route. This Linux x86_64 fixture used
model-free lexical search, while the service suite separately exercised installed
real models. Native macOS/Windows service execution remains outside this host's
evidence. Platform CI and supervisor-double checks retain their recorded scope.

Desktop Chromium and phone WebKit flows cover the service-backed dashboard.
The final iPhone-sized WebKit run exercised nine actual analytical requests,
verified machine provenance and reported no browser errors. The final frozen
runtime also passed all 27 week/month/full-history catalogue comparisons exactly.
Each comparison includes answers, column types, scope, source revisions, warnings
and coverage. The approved single-cell FLOAT8 interpolation exception was unused.

### Final concurrent-load measurement

Four independent SDK readers completed five rotated passes over nine queries and
three history windows while a synthetic writer ingested native history and
changed memories. All 540 results matched the frozen answers and metadata
exactly, with 20 observations per query/window and no FLOAT8 exception used.
Every read overlapped an index or memory request. The read window lasted
416.718 seconds, yielding 1.296 successful queries per second. Overall median
latency was 2.168 seconds and p95 was 8.750 seconds.

Each table cell gives median / p95 latency in seconds, measured from SDK call
entry through the validated result, including CLI/HTTP and admission waiting.
P95 uses the nineteenth ordered observation of twenty.

| Query | Week | Month | Full history |
| --- | --- | --- | --- |
| Prompts by agent | 1.36 / 4.07 | 2.89 / 5.15 | 1.76 / 5.07 |
| Agent and machine | 1.34 / 3.18 | 2.33 / 3.90 | 1.89 / 4.80 |
| Response verbosity | 1.44 / 3.20 | 2.31 / 6.93 | 2.17 / 3.93 |
| Model usage | 0.96 / 2.67 | 1.66 / 4.72 | 2.56 / 5.95 |
| Session duration | 1.73 / 5.68 | 1.56 / 6.23 | 2.81 / 4.38 |
| Turn duration | 1.24 / 3.63 | 2.33 / 3.62 | 5.11 / 12.22 |
| Tool duration | 1.97 / 4.78 | 4.04 / 5.58 | 7.82 / 9.54 |
| PostgreSQL mentions | 1.52 / 5.27 | 2.71 / 4.82 | 7.46 / 10.72 |
| Daily prompting | 1.32 / 7.37 | 2.27 / 5.06 | 1.63 / 3.55 |

The writer completed its seed and twenty append/correction indexes, including
one admitted index that drained after the read window. Nineteen complete memory
cycles created, revised and forgot a cited record. All writes succeeded, with
one deliberately stale revision returning the expected HTTP 409. Whole-index
latency had a median of 18.624 seconds and p95 of 34.705 seconds, including native
parsing, upload and search projection. Memory creation median / p95 was
20 / 37 ms, revision was 236 / 3,443 ms, and forgetting was 233 / 2,852 ms.
The writer used a separate group so real-history answers stayed fixed. The
four-reader committed-state regression separately verifies changing selected data.

PostgreSQL had a 4 GiB, two-CPU limit and Qdrant a 1 GiB, one-CPU limit. Fresh
cgroup peaks, including startup and warm-up, were 2,905,169,920 bytes for
PostgreSQL and 738,840,576 bytes for Qdrant. The client/service test cgroup peaked
at 146,829,312 bytes. There were no OOM events or deadlock/conflict increments.
One transaction-ID lock wait was sampled. PostgreSQL experienced CPU throttling
under its configured limit. Backend I/O counters were available. Client-only
I/O accounting was unavailable and is recorded as an observational limitation.
The host also ran unrelated workloads, recorded in the private measurement.

This workload establishes exact answers, bounded completion and write progress.
Its month-query p95 values exceed the proposed 500 ms interaction target.
Full-history text/tool scans and concurrent tail latency remain performance
limitations. The private evidence is retained under
`postgres-migration/mixed-four-reader-sI85TQTw`, run
`48007443107344f09ab8373d9520a97e`, in `mash-artifacts`.

### 1. Query execution and authorization

For native PostgreSQL, inspect the actual plans and parameter behavior before
changing the query formulation. Preserve every selection dimension, undated
coverage, memory eligibility, masking, output limit and transaction-bound scope.
Compare selective aggregates, broad scans and joins on the complete rehearsal
layout. Apply only changes with demonstrated result parity and measured benefit.

Any further extension candidate follows the compatibility gate below.

Pin a verified extension release, PostgreSQL major version and container digest
in a disposable fixture. Reproduce the actual logical views, restricted reader,
transaction-bound authorization context and prepared scalar parameters. Exercise
date and machine scopes, raw-payload exclusion, nulls, NUL representations,
Unicode, joins, quantiles and empty results.

Capture `EXPLAIN` for each catalogue query and identify the executor actually
used. Check custom and generic prepared plans, SQL and security-definer functions,
row policies and repeatable-read behavior. Record rejected or PostgreSQL-executed
query shapes explicitly. Disable external filesystem/network access and extension
installation or autoload for analytical readers. Re-run the existing SQL escape
and authorization tests against the extension-enabled fixture.

### 2. Matched performance and write-load measurements

Use the frozen month facts for the first comparison, verifying source hashes and
result parity. Then measure week, month and full-history scopes through the real
Mash service and Python SDK. Compare ordinary PostgreSQL and extension execution
on the same physical layout with the same resource ceilings. Include the complete
authorization, scope, provenance, transport and conversion costs.

Measure the nine existing queries serially and with four concurrent readers.
Report per-query p50/p95, throughput, errors, memory and CPU. Repeat while bounded
ingestion appends and corrects chats, memories are edited and history is forgotten.
Record publication latency, conflicts, lock waits and acknowledged-write recovery.
Retain the six-agent ingestion contracts and independently verify query results
through concurrent changes. The proposed interaction target is a month-query p95
below 500 ms, subject to review against the complete measured workload.

### 3. Integration after the measured decision

If the extension passes compatibility and performance review, provision it with
PostgreSQL and select its executor inside the existing bounded analytical
transaction. Preserve SQLx/Tokio writes, logical schema, typed API, Python entry
points, saved reports and visualization contracts. Expose useful executor
diagnostics for unsupported query shapes. Keep extension configuration and memory
limits owned by the service installation.

If the results require another candidate, compare PostgreSQL columnar extensions
or persistent DuckDB against the same transactional and analytical workload.
Evaluate storage duplication, update/delete propagation, query freshness, reader
authorization and backup/restore before choosing one. Persistent DuckDB requires
a service-owned database and validation of its write conflicts and constraint
behavior. Every candidate must provide native atomic multi-table transactions.

### 4. Operations, migration and completion

Validate the pinned Compose installation, startup readiness, upgrade procedure
and backup/restore on supported server platforms. Verify the populated-database
migration and canonical archive comparisons with the selected analytical
execution path. Extension integration additionally requires supported-platform
availability and extension upgrade/restore checks. Exercise CLI, MCP, SDK and
dashboard through the same
service, including outage and recovery. Finish the removal and acceptance work
listed below, then prepare the production cutover with an explicit rollback
boundary and preserved source inventory.

The current PostgreSQL rehearsal has migrated approximately 1.619 million
messages across four machines, with independent canonical archive parity after
the compact-metadata migration. Its captured source copies lack some historical
source-contribution identities and parent-only ancestry. The conversion retains
the available canonical facts, and the original source archives remain recoverable.

## Architecture

```mermaid
flowchart TD
  A[Agent histories on each machine] --> B[Mash ingestion client]
  B --> C[Durable pending uploads and checkpoints]
  C --> D[Authenticated Mash service]
  E[CLI, MCP, dashboard and Python SDK] --> D
  D --> F[PostgreSQL history database]
  F --> G[Derived Qdrant search index]
  D --> G
  D --> H[Bounded analytical results and canonical selections]
```

### Responsibilities

| Component | Responsibility |
| --- | --- |
| Ingestion client | Detect native histories, parse all six supported agents, normalize and mask records, durably queue uploads, advance checkpoints after acknowledgement |
| Mash service | Authenticate machines, enforce group scope, apply canonical changes, serve history and memories, run analytics, coordinate search projection and emit change events |
| PostgreSQL | Own chats, messages, derived turns, memories, evidence, tombstones, source revisions, coverage, ingestion receipts and search freshness evidence |
| Qdrant | Hold rebuildable dialogue search documents and vectors |
| Dashboard | Present one history source with machine filters, setup, status, search, transcripts, memories, Insights and Themes |
| Python SDK | Submit bounded analytical queries and obtain selected canonical data for numerical analysis and charts |

The client has no queryable canonical history database and owns no Qdrant
collection. Pending uploads are bounded delivery state. Their lifecycle ends
after a matching durable acknowledgement. Native agent databases remain read-only
inputs and may still require Rusqlite.

## Storage and Rust implementation

Use PostgreSQL through SQLx on Tokio, with its PostgreSQL driver, bounded pool,
parameter binding and migrations. Retire sqlc generation for canonical storage.
Keep concrete typed functions and records. SQLx query checking and disposable
database integration tests verify schema agreement. Builds must remain possible
without access to a developer's private database.

Use native PostgreSQL types for queryable facts, including timestamps, booleans,
counts, durations and structured metadata. Store canonical UTF-8 message and chat
text as `bytea`, with PostgreSQL's native storage compression. Real histories
contain NUL characters, which PostgreSQL `text` rejects. Opaque canonical tool
payloads and staged source records use `json`, which preserves escaped NUL.
Typed reads and portable archives preserve the original strings exactly.
Maintain masked analytical text alongside these values, representing NUL as
`␀` (U+2400) and reporting that representation in result warnings. Analytical
counts and timing queries avoid loading large text values. The one-off migration
tool decodes the legacy packed-text format.

Keep message identity, ancestry, timestamps, model attribution and scalar dialogue
statistics in a compact `messages` table. Store raw and masked transcript/tool
payloads in `message_payloads`, keyed one-to-one by group, machine and message.
The canonical writer inserts both rows in one statement inside its transaction.
Deleting metadata cascades to its payload. Canonical readers reject a missing
required payload. Analytical metadata queries prune the unique payload join.
Migration 17 creates a fresh compact metadata heap and retains the original
payload heap, preserving bytes without duplicating the largest stored values.

`dialogue_characters` equals PostgreSQL `char_length` of masked dialogue and
`has_dialogue` equals `btrim(dialogue_text) <> ''`, including PostgreSQL's default
space-only trimming. The separate canonical projection-presence flag preserves
readiness counts. Query transactions disable JIT compilation to avoid seconds of
compilation overhead on interactive scoped aggregates. Statement, memory and
output bounds continue to apply.

Startup schema migrations use a dedicated acquired connection with a bounded
30-minute statement timeout for bulk backfills and advisory-lock acquisition.
This bounds each statement, so a series of migrations can take longer. The
startup connection closes on success, failure or cancellation. Ordinary pooled
connections retain their 30-second timeout. Failed transactional migrations
retain the preceding committed schema.

Scope identities and foreign keys by authenticated group and source machine.
Preserve stable chat/message IDs, branch ancestry and source provenance through
migration. Identical provider IDs from different machines must remain addressable.
Deduplication policy must preserve evidence of source contributions and must be
consistent between browsing, search and analytics.

Derive turns on the service after canonical message changes. Persist tool activity
and model metadata in typed queryable form using the existing canonical
interpretation rules. Preserve unknown timestamps and missing model/duration
coverage instead of substituting zero or inferred certainty.

Preserve current memory kinds and lifecycle from the active model and migrations,
including citation fingerprints, stale evidence, supersession, confirmations,
operation receipts and forgetting. The historical SQLite creation script alone
does not describe the current record schema.

Apply schema migrations under PostgreSQL migration locking. Reject unsupported
future versions before accepting writes. Health and diagnostic reads never
migrate. Connection settings refer to server-side secrets and never expose
database credentials through the browser, SDK, logs or error serialization.
Support authenticated PostgreSQL TLS and local connections with explicit policy.

## Ingestion, failure recovery and search

1. A client creates a stable operation ID and digest for a bounded canonical
   upload, and durably records the payload before sending it.
2. The service authenticates group/machine identity independently of request data.
3. Each bounded command has its own delivery sequence and transactional receipt.
   Begin and append commands durably stage a source. The commit command replaces
   its canonical contribution and derives affected turns in the same transaction
   as its receipt and history revision. Staging advances delivery progress while
   leaving canonical history at its last complete contribution. Completed scans
   reconcile missing sources only within their authoritative discovery scope.
4. The acknowledgement identifies that committed operation and revision.
   Repeating the same ID and digest returns its recorded result. Reusing an ID
   with different content fails. A connection loss is resolved through receipt
   lookup or the same idempotent operation.
5. The client persists the acknowledged checkpoint before discarding the payload.
   Restart recovers pending uploads and incomplete checkpoint updates.
6. Search projection follows the history commit. Certification requires matching
   committed history and the current search recipe. Partial Qdrant writes leave
   search visibly incomplete and can be rebuilt from PostgreSQL.

Transactions serialize conflicting changes to a source while allowing independent
machines to ingest concurrently. Stale writers, forgotten chats and superseded
source instances cannot resurrect deleted history through retries or backfills.
Scope deletion intent across provider contributions and derived artifacts.

Review existing TLA+ models for admission, receipts, commit/certification ordering,
retries, backfills and tombstones. Replace local-store assumptions and map each
atomic action to its actual PostgreSQL transaction or awaited Qdrant operation.
Pair modeled failures with Rust boundary and process interruption tests.

Retain the existing embedding recipes, cosine retrieval, BM25, RRF, reranking,
masking and dialogue-only search behavior. Move ownership of search indexing to
the service. Explicitly configured inference workers remain bounded and
authenticated. No implicit billable retries or automatic model downloads are
introduced by this migration.

## API, clients and configuration

Replace `[shared]` and local/both destinations with a single server connection
and stable machine identity in strict TOML. Server configuration owns PostgreSQL,
Qdrant, group membership and inference settings. Bind service installations to
loopback by default and retain authentication on loopback.

Route every normal CLI and MCP operation through the same typed application
client, including search, chat lists, view, memory mutation, query, export,
import, forgetting and status. Indexing uses the ingestion client. Keep MCP
wrappers independent of CLI argument construction.

Retain source machine filters and agent-native deep links. Remove storage-source
flags from the advertised interface. Released Raycast contracts require a
coordinated transition of their existing flags and serialized fields. Any
temporary input normalization maps directly to the sole service and must have
an identified consumer and removal condition. It cannot retain an old backend.

Add service-side memory mutation and archive operations where the old service
only supplied reads. Preserve typed errors, admission, operation receipts,
revision conflicts and output masking. Regenerate OpenAPI and TypeScript
contracts from the final types.

## Analytics and Python

Execute ordinary analytical SQL on the service against versioned logical
PostgreSQL views. Bind values, enforce group and machine scope independently
of query text, use read-only transactions and bounded execution, row and byte
limits. Restrict query capabilities and database privileges so analytical SQL
cannot mutate history, invoke unsafe functions or reach other groups.

Authorize each SQL statement against its protected transaction context and
deadline. PostgreSQL's statement timeout and the service's complete request
timeout bound work admitted before expiry. Keep this authorization stable within
a statement so metadata aggregates can prune text columns and inline scoped
CTEs. Maintain indexed warning flags and undated-message predicates alongside
canonical writes, including inherited chat metadata warnings.

Maintain output-safe analytical text with canonical writes using the existing
credential masker. Analytical expressions operate on these safe fields so text
transforms and aggregates preserve the output privacy boundary. Preserve raw
canonical fields according to the configured capture policy. Derive branch-aware
tool invocation measurements in the same transaction as changed messages and
turns, reusing the existing pairing and duration-evidence rules.

The SDK uses the Mash service credential and never receives PostgreSQL access.
Keep `from mash import insights`, saved query definitions, provenance, source
revisions, coverage and chart interfaces. Replace the former standalone DuckDB
snapshot executor with direct service queries, using the selected analytical
executor inside PostgreSQL. Remove snapshot planning and whole-history JSON
loading. Topic modeling and clustering
receive bounded canonical selections for their Python algorithms.

Migrate saved local report scopes to their originating machine. Preserve selected
chat scopes and date semantics. Invalidate results tied to earlier snapshots.
Forgetting invalidates affected reports and derived evidence. Retain the current
visualization library and interactive charts through the engine change.

Benchmark prompt share, daily prompts, agent/machine combinations, verbosity,
session distributions, turn duration, tool duration and themes over week, month
and full-history scopes. Record preparation, query, network and rendering times
separately, with concurrent ingestion and reproducible source identities.

## Dashboard and installation

Replace the storage selector with all-machines and selected-machine filters.
Remove live-peer/published-copy routing and source fallback. A failed server
connection must be visible. Use one bounded server event stream, with reconnect
reconciliation and the existing transcript scroll-position behavior.

Update setup, settings, Machines, status, service controls, search, quick search,
transcripts, attachments, memories, Insights, Themes, reports and deep links.
Show pending and acknowledged ingestion honestly. Keep host-local supervisor
actions separate from history access and retain their existing allowlists.

Provide a coherent single-machine installation of PostgreSQL, Mash service and
Qdrant, plus a client-only installation pointing to another server. Preserve the
thin desktop shell. Fleet supervision, doctor, upgrades and uninstall must
understand ownership of each service and its data. Credentials stay server-side
or in the platform's existing private client configuration.

## Migration and rollback

Read inventoried existing SQLite databases through one-off operator tooling
stored with the private migration artifacts. Validate its supported input schema
versions explicitly. Keep this tool, its legacy decoder and its SQLite schema
handling outside the shipped binaries, SDK, dependencies and regular setup.
Keep native agent SQLite readers independent of canonical storage migration. Preserve
portable archive readability and attachments while moving archive ingestion and
export to the service.

Inventory sources and revisions before migration. Pause old writers for the
cutover and identify server history plus unacknowledged client contributions.
Import bounded batches with durable receipts and resumable progress. Preserve
canonical identities, source membership, raw text, metadata, branches, memories,
citations, tombstones and coverage. Derive and verify turns using the active
rules. Confirm supported schema versions and decode their actual current layout.

Verify record counts, canonical hashes and representative queries independently
before changing client endpoints. Keep original files recoverable until explicit
cleanup. Rollback before accepting new PostgreSQL writes restores the previous
endpoint. After new writes, rollback requires exporting or reconciling those
writes first. Never describe a pointer switch alone as lossless rollback.

Search collections remain derived. Reuse verified compatible vectors where
possible, while preserving history-bound certification. Record any deliberate
rebuild and its readiness separately from the successful history migration.

## Implementation sequence

The Beads epic owns status and dependencies for these work packages.

1. Define service contracts, schema, naming and acceptance evidence. Update
   contradictory development instructions to the approved architecture.
2. Implement SQLx/PostgreSQL storage, migrations and typed canonical operations.
   Wire service initialization, history routes, memory mutations and search
   freshness to it. Verify with a disposable PostgreSQL instance.
3. Replace local ingestion and publication with durable direct uploads. Route
   application clients to the service and delete local search/history branches.
4. Move analytical execution to PostgreSQL views and update the Python SDK,
   reports and canonical selection APIs.
5. Convert the dashboard to one service and machine filtering, including all
   setup, status and live-update behavior.
6. Complete loopback provisioning, client-only setup, fleet lifecycle and
   portable archive operations. Prepare the separate one-off migration tool.
7. Remove superseded code, dependencies, generated SQL, flags, config, fixtures,
   documentation and diagrams. Update user-facing terminology throughout.
8. Perform complete acceptance, performance and migration audits, then land
   validated commits through the normal merge workflow.

## Completion evidence

| Requirement | Required evidence |
| --- | --- |
| PostgreSQL is canonical | Normal ingestion/read/memory/export/import routes operate against a real PostgreSQL database and survive process restart |
| Client storage is minimal | Fresh client installation creates no canonical SQLite or Qdrant index, and pending-upload state clears after acknowledgement |
| One deployment model | Loopback works with external network disabled, and two remote clients use the same APIs and machine filters |
| Canonical fidelity | Before/after IDs, hashes, branches, turns, tool metadata, memories, citations, attachments and tombstones match independent oracles |
| Reliable ingestion | Failure before commit, lost acknowledgement, concurrent upload, stale writer, restart and retries preserve exactly the committed canonical state |
| Forgetting | Replays cannot restore deleted history, search and analytical evidence are invalidated, and removal completes across derived artifacts |
| Analytics | SDK and dashboard return equivalent scoped answers, month/full-history queries complete within configured bounds without eager text snapshots |
| Dashboard | Desktop Chromium and phone WebKit acceptance covers setup, filtering, search, transcript, memory, charts, outage and reconnect |
| Simplification | Inspect all production entry points and dependency manifests, remove retired local/shared backends, and verify SQLite migration tooling is absent from the shipped product |
| Terminology | Audit CLI help, configuration, SDK, dashboard, website, docs, diagrams and generated schemas for obsolete product language |
| Quality | Focused Rust and property tests, protocol checks, complete Python suite, frontend lint/knip/check/test/build, reviewed visual baselines and release-batch validation |

Tests on new helpers alone cannot establish completion. The final audit must
exercise public entry points against PostgreSQL and Qdrant and inspect the
remaining code paths for each requirement above.

# One Mash service with PostgreSQL history

PostgreSQL is the implemented service foundation. A bounded `pg_duckdb` evaluation
found compatibility failures and slower execution for its tested month aggregate.
Native query simplification has improved machine aggregates through the existing
protected views and reduced turn-selection cost. The combined implementation has
passed functional, browser, operational and bounded concurrent-load checks.
The optimized full workload passes exact results and concurrent-write checks,
with multi-second tail latency remaining on expensive full-history queries.
On December 6 the user selected PostgreSQL with TimescaleDB for the HTAP
deployment, and releases 0.4.0 through 0.4.2 shipped that. On December 9
TimescaleDB was removed: from 0.5.0 the service runs on stock PostgreSQL with
no extension, in a new database that does not read the earlier one. [The decision](#2026-12-09-timescaledb-removed) records why; the
TimescaleDB and Hypercore measurements below are kept as the record of the
design through 0.4.2.
Production cutover requires the source inventory and rollback procedure below.
The user's December 5 requirement makes
database-managed multi-table transactions mandatory.

## Decision and scope

Mash uses one service-owned PostgreSQL history database and one derived
Qdrant search index. The database is stock PostgreSQL 19; releases through
0.4.2 added the TimescaleDB extension for one analytical table. Every client uses the authenticated Mash HTTP API. The
service can run on loopback for one machine or on another machine for several
clients. A loopback installation works without external networking after its
dependencies and any selected models are installed.

This is the implementation specification for the user-approved replacement of
local silver, local gold and SQLite canonical storage. Delivery is tracked in
Beads epic `mash-4cph`. Normal entry points use the service implementation,
with functional, operational and performance evidence recorded below.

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

### Extension evaluation results

The December 6 review evaluated alternatives to the tested `pg_duckdb` release.
Native PostgreSQL is the measured baseline. Its completed functional and
operational checks remain evidence for the service foundation. TimescaleDB
performance measurements and remaining limits are recorded in `mash-27aq`.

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

The broader review considered PostgreSQL columnar extensions and
database-managed analytical mirrors against the service's SQL, transaction,
freshness, mutation and recovery requirements. Existing `pg_duckdb` results
apply to their recorded version, layout and query shapes.

On December 6, the user chose PostgreSQL with TimescaleDB as the implementation
direction, prioritizing a manageable deployment alongside analytical performance.
Remaining slow queries will be profiled and tuned within this architecture.
TimescaleDB Hypercore 2.32.2 was the pinned implementation through 0.4.2. Its hybrid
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

That bounded result left full SDK requests, real text, turns/tools, long-chat
replacement and recovery for subsequent verification. The projection adds
duplicate metadata and maintenance work. The implementation uses one set-based
insertion after turn/tool derivation in `finish_chat`, within the existing
PostgreSQL transaction. A foreign key to canonical chats supplies deletion
cascades for replacement and forgetting. The disposable adoption check
subsequently verified compressed chat and machine cascades, replacement,
rollback, old/fresh snapshot visibility and cross-scope identity collisions. It
also preserved null, negative and signed-bigint boundary timestamps through
native chunk conversion.

Three paired synthetic replacement rounds measured 100, 1,000 and 10,000-message
chats. Heap/projection median totals were 75.8/72.9 ms, 587.6/548.2 ms and
7.25/9.47 seconds. The 10,000-message projection insertion itself took 430 ms
median and generated 19.4% more median WAL across the whole replacement. These
SQL approximations use sequential writes and synthetic derivation readbacks.
The small sample makes the apparent smaller-case gains uncertain. Actual Rust
ingestion and concurrent analytical requests remain acceptance requirements.

Qualify TimescaleDB query adaptations against exact answers, database-enforced
authorization, ordinary transaction behavior and the complete analytical
catalogue under concurrent ingestion. PostgreSQL plus PeerDB replication into
ClickHouse was considered during the review. The user's later December 6
instruction favors retaining TimescaleDB and simplifying deployment. Further
work will address measured bottlenecks within that selected architecture.

### Full-workload Hypercore qualification

Migration 18 and its normal ingestion path are implemented. The current build
passed 75 disposable PostgreSQL contracts, including compressed replacement,
cascading deletion, rollback, migration fencing and protected analytical reads.
The protocol gate passed 20 positive models and 41 deliberately broken variants.
The owned lifecycle test passed graceful restart, process termination, compressed
history backup/restore and search replay with forgotten history still absent.
These are Linux service tests. Subsequent Windows client CI on `e0db84d3` passed
both library partitions and the CLI suite on their first attempts.

The analytical role has no permission to execute TimescaleDB extension routines.
Its transactions disable `timescaledb.enable_sparse_index_bloom` because generated
Bloom expressions otherwise invoke denied helpers. The protected production path
still uses native columnar scans and chunk exclusion. The complete performance
measurement uses this exact setting.

The full real-history rehearsal migrated in 59.2 seconds. Its native conversion
policy converted 47 of 49 chunks, retaining two recent rowstore chunks. PostgreSQL
17.12 and TimescaleDB 2.32.2 ran with a 4 GiB, two-CPU limit, 128 MiB shared buffers
and 4 MiB query workspace. The matched native control used PostgreSQL 17.12 on
the same fixture before migration. Each arm ran a 27-query warmup followed by
540 SDK requests, four readers, two admitted queries and concurrent CLI ingestion
plus memory mutations in a separate synthetic group.

Both arms matched every frozen answer and supporting metadata exactly. Each
query/window has 20 observations. The approved one-cell floating-point tolerance
was unused. Every read overlapped an ingestion or memory request. Latency includes
the SDK, CLI/HTTP transport, admission waiting and validated result transfer.

| Scope | Query | Native median / p95 | Hypercore median / p95 |
| --- | --- | --- | --- |
| Week | Prompts by agent | 1.76 / 3.37 s | 1.79 / 3.90 s |
| Week | Agent and machine | 1.36 / 2.65 s | 0.96 / 5.57 s |
| Week | Response verbosity | 1.01 / 2.11 s | 1.21 / 11.74 s |
| Week | Model usage | 1.06 / 3.95 s | 1.26 / 2.46 s |
| Week | Session duration | 1.34 / 2.75 s | 0.84 / 2.21 s |
| Week | Turn duration | 1.57 / 3.67 s | 0.99 / 5.22 s |
| Week | Tool duration | 1.92 / 2.71 s | 1.64 / 8.60 s |
| Week | PostgreSQL mentions | 1.21 / 2.77 s | 1.27 / 6.76 s |
| Week | Daily prompting | 1.27 / 1.81 s | 1.11 / 5.54 s |
| Month | Prompts by agent | 1.91 / 5.19 s | 1.19 / 2.30 s |
| Month | Agent and machine | 1.79 / 3.67 s | 1.47 / 3.25 s |
| Month | Response verbosity | 1.82 / 4.58 s | 1.52 / 2.18 s |
| Month | Model usage | 1.51 / 2.80 s | 1.44 / 5.48 s |
| Month | Session duration | 1.01 / 2.79 s | 1.71 / 8.15 s |
| Month | Turn duration | 1.81 / 2.92 s | 2.31 / 4.55 s |
| Month | Tool duration | 3.89 / 6.78 s | 3.79 / 9.74 s |
| Month | PostgreSQL mentions | 2.52 / 3.85 s | 13.40 / 17.69 s |
| Month | Daily prompting | 1.88 / 3.48 s | 2.29 / 5.84 s |
| Full history | Prompts by agent | 1.64 / 2.86 s | 2.85 / 6.86 s |
| Full history | Agent and machine | 1.49 / 3.93 s | 3.01 / 8.04 s |
| Full history | Response verbosity | 2.57 / 4.53 s | 2.73 / 8.08 s |
| Full history | Model usage | 2.62 / 4.07 s | 2.35 / 11.89 s |
| Full history | Session duration | 2.16 / 3.11 s | 3.19 / 8.02 s |
| Full history | Turn duration | 1.51 / 3.73 s | 6.84 / 10.35 s |
| Full history | Tool duration | 6.90 / 8.34 s | 6.08 / 10.59 s |
| Full history | PostgreSQL mentions | 7.09 / 8.34 s | 16.46 / 20.80 s |
| Full history | Daily prompting | 1.22 / 1.91 s | 2.64 / 7.22 s |

Native throughput was 1.652 requests/s over 326.8 seconds. Hypercore throughput
was 0.988 requests/s over 546.6 seconds. Overall median/p95 rose from 1.860/6.785
seconds to 2.208/14.613 seconds. The candidate therefore needs further query and
layout tuning. Several month metadata medians improved, while text predicates
and full-history turn duration regressed substantially.

The native writer completed 20 indexing requests at 14.16/31.70 seconds
median/p95. Hypercore completed 25 at 23.62/42.14 seconds. All writes succeeded.
Memory create/revise/forget medians remained between 19 and 27 ms across arms.
The longer Hypercore read window allowed additional growing-history writer
cycles, so these write distributions include different cycle counts.

PostgreSQL's sampled memory peak rose from 3.72 GB to its 4 GiB cap, with memory
reclaim events and zero OOM events. Measured physical reads rose from 0.31 to
77.88 GB and temporary-file output from 6.92 to 13.40 GB. No deadlocks occurred.
One-second memory samples are lower bounds on run peaks. The harness cgroup's
I/O counter was unavailable and is recorded as an observational limitation.
This is one full run per arm in native-then-Hypercore order on a shared host.
Both arms warmed up, but order, cache state and the migration's layout/statistics
changes remain comparison limitations.

Private evidence is under `postgres-hypercore-full-20261206`, with native run
`6b7025e8a7a646a4a73c350769b1fdd6` and Hypercore run
`cad28b1115c245d7b2ba8bfec8816bbe`. Binaries, source changes, input hashes, exact
comparisons and resource observations are retained. Local Optuna and MLflow
records contain provenance hashes and aggregate measurements.

A subsequent serial protected-path probe passed 18 exact answer/envelope
comparisons and six execution-plan metadata checks. Answer execution dominated
the measured stages. Authorization, revision, undated counts, warnings and
cleanup together generally took 50–100 ms. The month text plan selected 55,612
metadata rows in 65 ms, then scanned all 1,618,862 group payload rows in 7.85
seconds, reading 3.30 GB. Its hash join spilled approximately 144 MB each way.
The full-history text plan also scanned the entire payload table and spilled.

Turn and tool plans expose additional costs. Full-history turn membership
visited the canonical message set twice, with one scan estimated at 29,277 rows
and returning 1,618,862. Tool selection scanned projected endpoint membership
twice and substantially underestimated intermediate hashes. Compressed chunks
already had automatic statistics after conversion. These findings support
targeted payload access and membership-query improvements. The fixed source
and plans are retained under `hypercore-stage-probe-20261206-HjQLplWs`.

### Selective payload access and ingestion recovery

Migration 19 keeps group, machine and tombstone authorization in an ungranted
private metadata view with a security barrier. Its outer view resolves masked
text by the full authorized message key. This permits sorting and limiting
metadata before fetching output text. Missing payloads retain SQL NULL values.

The first three-repeat comparison reduced the month literal-text median from
11.730 to 1.214 seconds by replacing the complete payload scan with indexed
lookups. A second registered comparison tested the layered authorization view
against that scalar-lookup predecessor. All 36 result calls matched exactly,
and all 12 protected execution plans completed.

| Query | Scalar-view median | Layered-view median |
| --- | ---: | ---: |
| Month literal-text aggregate | 1.137 s | 1.113 s |
| Full-history literal-text aggregate | 5.753 s | 4.272 s |
| Month sorted text output, 100 rows | 20.955 s | 0.379 s |
| Full-history sorted text output, 100 rows | 58.259 s | 1.033 s |

Each text column in the sorted output now performs 100 payload lookups. Its
predecessor performed 558,287 for the month selection and 1,618,862 for full
history. Metadata-only plans continue to omit payload access. Nine focused
backend cases pass for the installed view, covering hostile predicates,
authorization expiry, colliding group/machine IDs, tombstones, denied private
access, masked and missing payloads, compression and migration rollback/fencing.

These are warm serial database timings with three samples per cell under the
same 4 GiB and two-CPU limits. They exclude HTTP, service admission and SDK
transport. The complete mixed-load comparison remains the acceptance gate.
Private evidence is under
`hypercore-payload-access-20261206-HjQLplWs/layered-fuIkBVCy`.

The next registered comparison preserved correlated first-match probes for
chat and turn membership. Its 36 timed answers matched exactly and 12 protected
plans completed. Month turn-query medians improved from 883 to 581 milliseconds,
and full-history medians improved from 1,586 to 556 milliseconds. The full-history
plan reduced physical block reads from 105,559 to 17,421. Tool-query alternatives
increased the measured duration-query medians and were discarded.

The selected change adds `OFFSET 0` inside the two canonical membership
subqueries. Nine focused backend cases and the complete 79-case PostgreSQL
contract group pass. Their coverage includes empty selections, empty chats and
turns, source-qualified identities, time boundaries and retained rows hidden by
tombstones. The change preserves the existing transaction and publication
boundaries, so the protocol models retain their current semantics. These
measurements also use three warm serial database samples. Private evidence is
under `hypercore-membership-probe-20261206-TZr1e8Ib`.

A separate deterministic ingestion regression reproduced a first-chunk deadlock
between PostgreSQL's chat-table writes and TimescaleDB's chunk foreign-key
creation. Ingestion retries the unchanged upload after a typed precommit
`40P01` and successful outer rollback, with at most eight attempts. Each attempt
repeats admission and receipt validation. The real reproduction, receipt replay,
state-preservation checks and injected failure matrix pass. The full protocol
group passes 22 positive configurations and 49 expected counterexamples.
The source boundaries and model assumptions are recorded in
[Native transaction retry](../../protocol/native-transaction-retry.md).

A subsequent six-writer first-chunk reproduction exhausted the original three
immediate attempts. Adding 100 and 200 millisecond waits passed four local
repetitions, but two Linux CI tests still exhausted that policy. The current
eight-attempt policy uses exponential equal jitter, capped at two seconds per
wait and 7.1 seconds of cumulative configured waiting. Database work and
scheduling can add to elapsed time. Three ten-writer runs pass, including two
with deterministic recovery on the eighth attempt and exact receipt replay.
The injected failure matrix also checks exhaustion and excluded error classes.

The finite retry limit can still exhaust under sustained contention. Deadlock
diagnostics include the ingestion phase and attempt number so admission,
acceptance, rollback and COMMIT failures can be distinguished. Each wait holds
no database transaction or lock. The protocol model covers these unlocked
states and assumes timer completion. The eight-attempt model and full protocol
suite pass, including all six retry counterexamples.

### Chat listing and archive import after the cutover rehearsal

The December 6 cutover rehearsal on a copy of real history found two plans
that grew with the size of the whole database.

Chat listing counts each chat's subagent chats. No index covered
`parent_chat_id`, so that count read every chat once per listed chat: 2.7
seconds for one machine's 2,197 chats, and 10 to 11 seconds through the HTTP
route for all 4,944, against a two-second client deadline. Migration 20 adds
the partial index `chats_parent` on `(group_id,node_id,parent_chat_id)` for
chats that have a parent, and replaces the writer guard with its own version
as migration 19 did. On 5,000 synthetic chats in a disposable database the
listing statement took 2,792 ms without the index and 50 ms with it. The
listing's other per-chat lookups already used the chat and message keys.

Archive import restores a machine in one transaction and derives each chat's
turns and tool activity by reading `message_details`. Its in-transaction
`ANALYZE` named the metadata table but omitted `message_payloads`, so the
payload side of that join kept the estimate it had before the machine existed
and was read by group and machine only, once per message. The refresh now
covers both tables with turns and tool activity, and the first one comes after
1,000 messages instead of 10,000, then at doubling counts.

| Import of synthetic history, one run each | 40,000 messages, 400 chats | 160,000 messages, 400 chats |
| --- | ---: | ---: |
| Before, database never analyzed | 95 messages/s | |
| Before, second machine after `ANALYZE` | 96 messages/s | |
| Payload statistics, first refresh at 10,000, never analyzed | 208 messages/s | |
| Now, database never analyzed | 455 messages/s | 408 messages/s |
| Now, second machine after `ANALYZE` | 454 messages/s | 503 messages/s |

These used a debug build against a disposable TimescaleDB container with 2 GiB
of memory and 128 MB of shared buffers, with 600-character messages and no
tool calls. They compare plans on one host. They do not predict another
host's rate. With the refresh in place the sampled statements were the
per-message insert and the per-turn updates, as in the rehearsal's run with
generic plans forced, which reached 680 to 1,040 messages per second and took
21 minutes 55 seconds for 1.02 million messages. The archive deadline
(`DEADLINE_SECONDS`, 30 minutes, with the matching route timeout and client
`BULK_TIMEOUT`) is unchanged and does not scale with archive size, so a
machine much larger than that one remains at risk until per-message round
trips are reduced or the deadline scales.

Each refresh holds a lock that conflicts with another `ANALYZE` of the same
table until the import ends. A second machine's import therefore waits at its
own first refresh, and the 30-second statement timeout cancels it when the
first import runs longer than that. Import large machines one at a time.

### Optimized Hypercore mixed workload

Commit `e0db84d3` completed the same 540-request SDK workload with all answers,
types, ordering, revisions, coverage and warnings matching the frozen catalogue.
Every query overlapped an ordinary ingestion or memory request. The existing
one-cell floating-point allowance was unused. All 27 query/window cells completed
their 20 observations, and every ordinary write succeeded.

Throughput reached 2.116 requests/s over 255.2 seconds. Overall median/p95 was
1.342/5.270 seconds, compared with 2.208/14.613 seconds for the initial Hypercore
implementation and 1.860/6.785 seconds for the native PostgreSQL control.
The service still used two analytical admissions, four SDK readers, a 4 GiB
database memory limit and two database CPUs. The same default-feature development
build profile, workload and frozen inputs were retained.

| Scope | Query | Optimized median / p95 |
| --- | --- | --- |
| Week | Prompts by agent | 1.114 / 2.671 s |
| Week | Agent and machine | 1.038 / 2.540 s |
| Week | Response verbosity | 1.157 / 2.559 s |
| Week | Model usage | 1.005 / 2.769 s |
| Week | Session duration | 0.787 / 1.989 s |
| Week | Turn duration | 1.415 / 2.880 s |
| Week | Tool duration | 1.667 / 3.217 s |
| Week | PostgreSQL mentions | 0.955 / 4.028 s |
| Week | Daily prompting | 1.357 / 2.977 s |
| Month | Prompts by agent | 1.106 / 2.611 s |
| Month | Agent and machine | 1.164 / 3.749 s |
| Month | Response verbosity | 1.206 / 4.133 s |
| Month | Model usage | 1.206 / 2.192 s |
| Month | Session duration | 1.260 / 3.270 s |
| Month | Turn duration | 1.759 / 2.929 s |
| Month | Tool duration | 3.018 / 4.630 s |
| Month | PostgreSQL mentions | 2.011 / 5.305 s |
| Month | Daily prompting | 0.855 / 3.321 s |
| Full history | Prompts by agent | 0.870 / 1.943 s |
| Full history | Agent and machine | 0.907 / 1.609 s |
| Full history | Response verbosity | 1.258 / 2.627 s |
| Full history | Model usage | 1.372 / 2.411 s |
| Full history | Session duration | 1.840 / 2.850 s |
| Full history | Turn duration | 1.356 / 2.228 s |
| Full history | Tool duration | 5.122 / 6.175 s |
| Full history | PostgreSQL mentions | 6.283 / 7.294 s |
| Full history | Daily prompting | 1.106 / 1.763 s |

Twenty indexing requests completed at 15.141/18.932 seconds median/p95,
including parsing, uploads and search projection. Eighteen operations of each
memory kind completed with p95 below 64 ms. The deliberate stale-revision request
returned the expected conflict. Run lengths and growing-history writer cycle
counts differ across the three arms.

PostgreSQL's sampled run peak was 3.584 GB. The run added no memory-limit events,
OOM events, deadlocks or database conflicts. Physical reads fell to 0.335 GB,
with 5.837 GB written and 6.018 GB of temporary-file output. PostgreSQL consumed
495.9 CPU-seconds during the 262.7-second resource window and was throttled in
2,263 of 2,627 CPU periods. The application/readers/writer cgroup peaked at
171,683,840 bytes. Backend lifetime peaks include previous trials, while sampled
run peaks remain lower bounds. Client I/O counters remain unavailable.

The proposed 500 ms month-query p95 target remains unmet under this concurrent
load. Full-history text and tool queries retain multi-second latency.
This is one measured optimized run following the previous controls, with shared
host, cache and execution-order limitations. It establishes exact results and
write progress for the tested workload. It does not establish a general latency
bound.

Private evidence is under `postgres-hypercore-optimized-20261206`, run
`b7c3f86fd59149d4947202b2cc2588e1`. Frozen binaries, source commit, input hashes,
resource time series and exact comparisons are retained. The local Optuna trial
and MLflow run record the completed comparison. Local `validate-dev` passed all
1,253 main tests, documentation tests, Clippy, generated contracts and deployment
fixtures. Exact-head Linux, Windows and native backend CI tests passed without
test retries.

The subsequent analytical-memory comparison retains the 4 MiB default. All 30
observations passed exact wire and decoded-answer comparisons. Raising workspace
to 32 MiB changed month-tool median from 1.443 to 1.333 seconds, full-history
tools from 3.138 to 3.365 seconds, and full-history text from 3.848 to 4.003
seconds. Month-tool spills disappeared, while the full-history tool plan chose
larger hash inputs and consumed more CPU. Text spilled in neither arm. The
three alternating repetitions per cell support retaining the measured default.
This diagnostic covers protected SQL execution with one reader, excluding SDK
transport and the separate provenance/warning queries. Its complete evidence
and resource limits are under `hypercore-work-mem-20261206`, run
`f3abbfb4cac4421aaaa69faccb2d6962`. It changed no production code or global setting.

### Hypercore integration sequence

Implement TimescaleDB on the PostgreSQL service branch, then qualify
it against the complete service workload before merging. PostgreSQL transactions
commit canonical history, the analytical projection, revisions and receipts
together. The physical projection is rebuildable from canonical metadata.

1. Verify the proposed hypertable's composite chat foreign key on TimescaleDB
   2.32.2, including compressed deletion, machine cascades, replacement, rollback
   and group/machine collisions. Measure whole-chat replacements at bounded
   synthetic sizes. Preserve the frozen month benchmark for comparison.
2. Add migration 18 with the compact projection, a chat deletion index, its
   foreign key and protected analytical view. A concrete bigint partition key
   preserves the nullable canonical millisecond field and avoids timestamp
   conversion during ingestion. Verify signed boundary values before adopting
   that representation. Backfill inside the migration transaction and retain
   the canonical heap's identity and ordinal constraints. Drain admitted writers
   with the native machine-table lock and install statement guards against each
   connection's compiled schema marker. Retained older pools must fail subsequent
   canonical mutations atomically.
3. Populate final projected metadata with one set-based insertion in
   `finish_chat`, after turn/tool derivation. Test replacement, reconciliation,
   import, source removal, forgetting and retirement through their normal entry
   points. Failure during projection work must roll back the entire native
   transaction, including its acknowledgement receipt.
4. Route analytical candidate-message scans through the protected projection.
   Preserve heap-backed chat/turn membership lookups and all logical view
   columns, authorization, masking, provenance and output limits. Exercise the
   existing restricted reader against the new view and compare exact answers.
   Supplement timestamp filters with partition-key bounds so PostgreSQL can
   prune older chunks while preserving null-date semantics.
5. Package pinned PostgreSQL 17 with TimescaleDB in Compose and disposable test
   services. Enable the extension through administrative initialization and
   retain separate application and analytical credentials. Document extension
   installation, its license, native conversion policy, backup/restore and
   upgrade procedures. Verify the image on supported host architectures.
6. Configure native conversion of eligible older chunks after validating its
   integer-time policy. Test conversion overlapping writes, historical
   corrections, cancellation, crash/restart and restore. Measure storage, WAL,
   memory, lock waits and ingestion latency alongside analytical performance.
7. Run the nine-query week/month/full-history catalogue through the SDK with
   concurrent ingestion. Compare exact results and supporting metadata with the
   frozen PostgreSQL baseline. Inspect query and admission time separately.
   Update the existing acceptance tasks with per-query median/p95 and remaining
   limitations, then run the stable release gates and complete the storage
   cleanup audit before merge.

<span id="2026-12-09-timescaledb-removed"></span>

### 2026-12-09: TimescaleDB removed

Mash 0.5.0 keeps history in stock PostgreSQL (`postgres:17.12-alpine` on
this date, PostgreSQL 19 from the next entry on, pinned by digest in
`deployment/compose/compose.yaml`) with no extension. The
Hypercore sections above, and the later numbered steps that name TimescaleDB,
describe the design that shipped in 0.4.0 through 0.4.2; their measurements
are historical and are not rewritten.

Why:

- **Packaging for a native runtime.** Running the service without containers
  needs a PostgreSQL that Mash can install on each supported platform. There
  are no TimescaleDB binaries for macOS that Mash could ship, so the extension
  tied the service to Linux container images.
- **Licence conditions.** Hypercore is under the source-available Timescale
  License, not an open-source licence. Distributing it made Mash carry a
  `mash-postgres` image, a licence notice and a condition on its users (the
  database schema may be changed only through Mash). Mash is MIT OR
  Apache-2.0 again with no such condition.
- **The measured cost.** On the real 1,638,837-message history at schema 22
  (2026-12-08, Xenia, one dump restored into each arm, the SQL of that day),
  the sum of the 130 statement-and-range cell medians was 104.0 s with
  TimescaleDB, 116.1 s (+12%) with a weekly-partitioned plain table and
  172.2 s (+66%) with one ordinary table. The heavy questions, whose time
  goes on sorting, window functions and the tool and chat joins, were within
  about 10% in every arm; TimescaleDB's lead was in sub-second metadata
  queries. Almost all of the single table's extra cost was one-day ranges
  (+18% without them): the generated SQL bounded a range on both `created_at`
  and `partition_key`, the planner multiplied the two selectivities into an
  estimate of one row, and chose a join order that took up to 12.1 s.
  Compression had saved about 6% of the database (0.4 GiB of 6.2 to 6.6
  GiB), because message text dominates it and was never in the hypertable.
  Private evidence is under `plain-pg-vs-timescale-20261208`.

  Schema 23 ships the one ordinary table, and `analytics/scope.sql` now
  bounds a range once per side, on `partition_key`, and excludes undated
  messages from a bounded range explicitly, which removes that estimate.
  Re-measured on 2026-12-09 with that change (all three arms rebuilt from
  one dump and alternated; TimescaleDB ran the unchanged SQL): 94.6 s with
  TimescaleDB, 106.4 s (+12%) with the single table and 104.8 s with weekly
  partitions. No cell exceeded 5 s in any arm (slowest 4.2, 4.3 and 4.1 s),
  the 26 one-day cells took 8.8, 7.2 and 7.5 s, and all 130 cells returned
  identical rows. The single table trails partitions only around 90-day
  ranges on the light metadata questions, by 100 to 220 ms a query; on
  ranges from an hour to three days it was the steadier of the two (no cell
  over 1 s, where partitions had one at 1.9 s). Under load the two led
  twice each within run-to-run spread. `analytics/source/selected.sql` and
  `analytics/provenance.rs` had the same doubled bounds and were changed
  the same way; those two were not measured.

  The single table was preferred because nothing is created at write time:
  with weekly partitions a fresh database produced 56 deadlocks (`40P01`)
  across the database tests run in parallel, and with the single table the
  same run produced none. Not measured: histories larger than 1.64 million
  messages, where the 90-day gap should grow.
  [Native transaction retry](../../protocol/native-transaction-retry.md)

The upgrade is a clean break, chosen by the owner. An in-place conversion
was built first and worked: a schema-23 migration that rebuilt the hypertable
as plain tables and dropped the extension, with `mash services start` and
`install.sh` starting the service once more on the TimescaleDB image so the
server could migrate, checking the extension was gone, then starting again on
stock PostgreSQL. It was set aside because it added a two-start upgrade path,
a second form of a released migration and failure handling for databases
whose extension could not be dropped, all of it code kept only for 0.4
installs.

What changed:

- The server creates its schema in one step, a single migration at schema 23,
  on stock PostgreSQL. A database whose migration ledger records any earlier
  schema is refused before anything is applied and left unchanged
  (`crates/mash-history/src/history/supported.rs`). The per-step migrations of
  releases through 0.4.2 are no longer in the build.
- `mash.message_analytics`, the one former hypertable, is one ordinary
  PostgreSQL table. The server no longer requires, checks for or uses TimescaleDB, and
  the reader's check against extension routines and its sparse bloom-index
  setting are gone. The analytical reader role is still created by
  `deployment/compose/postgres-init.sh`.
- `deployment/compose/compose.yaml` mounts new volumes, `history` for
  PostgreSQL and `search` for Qdrant. The earlier `postgres` and `qdrant`
  volumes are not mounted, read or deleted; the `mash` and `insights` volumes
  and `.env` (credentials, port, machine token) are kept.
- The first `mash services start` after a release through 0.4
  (`crates/mash-stack/src/lib.rs`, `stack/files.rs`) and `install.sh` start the service
  with an empty history and say so once. Each machine restores its history
  with `mash index` from the agents' own files. Saved memory, forgotten-chat
  decisions and chats whose source files are gone cross only through a
  portable export made with 0.4 and imported into 0.5.
  [What users see](../upgrades.md#upgrade-from-mash-04)
- `postgres.Dockerfile`, `timescaledb-init.sql`, `LICENSE-TIMESCALE` and the
  `mash-postgres` image are gone. A release publishes two images,
  `mash-server` and `mash-insights`.

### 2026-12-09: PostgreSQL 19

Mash 0.5.0 ships on PostgreSQL 19 instead: `postgres:19.0-alpine` in the
Compose stack and the `theseus-rs/postgresql-binaries` 19.0.0 builds in the
native runtime. 0.5 starts every installation on a new, empty database, so
this was the last release in which the major version could change at no
cost; there is no in-place major upgrade. The schema in
`crates/mash-history/migrations/23_history.sql` applies unchanged. The image
keeps its data in `/var/lib/postgresql/19/docker` and declares
`/var/lib/postgresql` as its volume, so the `history` volume is mounted
there. The Windows CI job still tests against the runner's PostgreSQL 17,
because nobody runs the service's PostgreSQL on Windows.
[Issue 205](https://github.com/mashhq/mash/issues/205)

Measured on the same real history on 2026-12-09, PostgreSQL 17.12 against
19.0 with the schema and SQL of that day, arms alternated: all 130
statement-and-range cells returned identical rows, and 19 was faster in 93,
within 10% in 37 and slower in none (sum of medians 97.6 s against 113.1 s;
one-day cells about twice as fast). Every plan changed shape. One regression:
on one of four non-empty one-hour ranges 19 answered the scoped chat list's
probe from the time index and ran 2 to 4 times slower than 17 (worst 1.9 s
against 0.46 s); other short ranges were faster. That run loaded message
text for the last seven days only, after the full copies filled the disk, so
it contains almost no disk reads; the 49 cells timed on the full copies
agreed. The same run showed that the single-bound form first written for
text selections in `source/selected.sql` and `provenance.rs` kept the planner
off the key's index (200 to 300 ms slower per statement); they now use an
equivalent form whose undated arm names key 0, which was faster than both.
Not measured: I/O behaviour at full size, larger histories, and the writer
with full message text. PostgreSQL 19 defaults to `lz4` for large values,
which made the database 3% larger. Private evidence is under
`plain-pg-vs-timescale-20261208/pg19`.

### 2026-12-16: Statement statistics and plans

The history database may use the contrib modules PostgreSQL's official builds
ship (AGENTS.md); both the native builds and the `postgres:19.0-alpine` image
carry the same set. Mash uses three, set alike on the native command line
(`crates/mash-stack/src/native/database.rs`) and in `deployment/compose/compose.yaml`,
which `native::children` tests compare:

- **`pg_stat_statements`**, preloaded with `track=top` and
  `track_utility=off`. Schema 55 creates it in `mash_diagnostics`, a schema
  with no `PUBLIC` access, when the owner is a superuser (the stack's is);
  otherwise the schema stays empty and nothing changes. The analytical reader
  has no `USAGE` on that schema and is a member of no role (so never of
  `pg_read_all_stats`); `RESTRICTED_LOGIN` refuses a reader that has either.
  Statement text is normalized (constants become `$n`) and Mash binds every
  history value, but a hand-written analytical query keeps its names and
  comments, so the text is history: a chat or memory forget, a machine's
  removal and a usage clear reset it after they commit
  (`history/statements.rs`), and only `mash-server --top-statements`, with the
  owner's credential, reads it. No route serves it.
- **`auto_explain`**, only when `[diagnostics] explain_analytics_over_ms` is
  set: at startup the server sets `session_preload_libraries=auto_explain`,
  that threshold, `log_analyze=off` and `log_parameter_max_length=0` on
  `mash_analytics_reader` in its own database (a non-superuser cannot `LOAD`
  it), and removes them when the setting is gone. Plans go to PostgreSQL's
  log, which `forget` does not reach; the documentation says so.
- **`pg_prewarm`**, preloaded for its autoprewarm worker, which records the
  shared buffers' blocks every 300 s and at shutdown and reads them back after
  a start. It needs no extension object.

Measured on a disposable copy of a real history (1.11 M messages, 1,812
chats, 553 k tool calls; schema 53) on PostgreSQL 19.0, on a host that other
work kept at a load average of 4 to 29 on 16 cores:

**`pg_stat_statements` under load.** Container of 2 GiB and two CPUs, shared
buffers 256 MB. Two readers each ran the 13 dashboard questions over 7 days,
30 days and all history twice through the restricted reader, as
`execution.rs` does, while a writer replaced a recent chat every 0.5 s in one
machine-locked transaction (60 chats of 7 to 1,409 messages, every row
deleted and written again, so answers stayed fixed: no reader result ever
differed). Seven runs per arm, alternated, each on a freshly started server
after a readers-only warm-up:

| | off | on |
| --- | --- | --- |
| queries/min, each run | 83, 97, 77, 37, 29, 49, 144 | 60, 57, 86, 64, 77, 67, 93 |
| queries/min, median | 77.2 | 67.4 |
| writer p95 ms, median of runs | 2,782 | 3,001 |
| writer median ms, median of runs | 304 | 221 |
| per-question engine time, on/off (geometric mean of 39 cells' medians) | | 0.94 under load, 1.07 readers alone |

Runs of one arm differed by up to five times, so the arms' difference (-13%
throughput, +8% writer p95, per question -6% to +7%) is within run-to-run
spread. The worst case for a per-statement cost, `pgbench` with two clients
alternating between two identical containers ten times, gave on/off 0.93
(select-only, about 45,000 statements/s) and 1.09 (simple update), each
median of ten pairs. Kept on by default.

**`pg_prewarm` (autoprewarm) on the native build.** A native PostgreSQL 19
cluster (builtin `C.UTF-8`) with the same history: warm the 13 questions over
7 days, stop, drop the data files from the operating system's cache
(`posix_fadvise DONTNEED`), start, ask them again. Three rounds per arm,
alternated:

| | without | with autoprewarm |
| --- | --- | --- |
| first question, ms | 835, 972, 894 | 509, 540, 543 |
| all 13, ms | 5,282, 5,861, 5,535 | 3,413, 3,572, 3,357 |
| restoring 256 MB of buffers | | 790 ms in the background |

With the files still cached (a restart without a reboot) both took about
3.0 s for the 13. So after a reboot, or a login that starts the service, the
first page answers as it does warm. Adopted.

**Not adopted, with the numbers:**

- `pg_plan_advice` / `pg_stash_advice`: the slow short-range plan recorded
  on 2026-12-09 did not reproduce with today's SQL. The 13 questions over the
  four busiest hours of the last 60 days took 73 to 431 ms (median of two),
  and one day 75 to 911 ms; the slowest day cell took 457 ms when timed
  again, its neighbouring days 428 to 452 ms and the seven days around it
  496 ms. There is no plan to pin, and the module cannot steer the
  aggregation and `UNION ALL` that dominate `scope.sql`.
- `pg_trgm`: the substring tests the builder's `contains` filter and the
  graph's find compile to (`position(... IN lower(...))`) cost nothing
  measurable over the scans they sit on: chat titles 57 to 138 ms against
  63 to 83 ms with no test; messages by title 399 to 462 ms warm; tool names
  439 to 527 ms against 374 to 412 ms for the whole scan; graph find 129 to
  150 ms against 168 to 176 ms without the label test. Under the scoped
  security-barrier views no index on the base tables could serve them
  either. Since no module that depends on collation was added, nothing
  differs between the native builtin `C.UTF-8` and the image's libc
  `en_US.utf8`.
- `btree_gin` / `btree_gist`: no index needs them.

Evidence (counts and timings only) is under `pg-contrib/load` in
`mash-artifacts`.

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

The subsequent native PostgreSQL query comparisons used the real schema-17
rehearsal database and retained the existing restricted reader and authorization
views. They measured provenance, warnings and query execution separately and
verified exact results before extending a successful change to the full catalogue.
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

Schema 28 adds `memory_records`, `memory_events` and `memory_links` to version 1
under the same policy: new views, security-barrier, scoped by
`authorized_scope()` and readable only by `mash_analytics_reader`, and four
columns appended to `memories` (`agent`, `machine`, `state`, `review`), which
is now the evidence-current subset of `memory_records` with the same rows as
before. The only stored change is the nullable `record_links.linked_at`. Every
record write bumps the node's `record_revision`, so saved reports over these
views are invalidated by the existing provenance.

Schema 29 adds `record_revisions.search_text`, a `tsvector` with a GIN index,
for ranking memory records ([records](records.md#read-limits-and-paging)). It
uses only PostgreSQL's built-in text search, so the database stays stock. The
migration fills the column for existing revisions in one statement, because
records number hundreds to a few thousand; no view exposes it.

Schema 30 adds `memory_reads` and `memory_misses` the same way, over
`mash.usage_events`; it stores nothing new. They are scoped to the authorized
group and machines on both sides, the machine that asked and the machine that
holds the record, and hide reads of forgotten records and reads made from a
tombstoned chat without waiting for the log's own pruning. A read does not
bump `record_revision`: a saved report over these views is a snapshot of a
log that ages out, and its provenance does not change when more reads arrive.

Schema 31 adds `mash.record_reviews`, the person's decisions about record
revisions ([records](records.md#reviews)), keyed like its neighbours by the
record owner's `(group_id, node_id)` and cascading from `record_revisions`.
`mash.effective_body` is the service's own function for a revision's masked
body with its reviews applied; the analytics reader may not run it, so the
views say the same inline. `memory_records` keeps its columns and appends
`review_action`, `reviewed_at`, `effective_state` and `effective_review`, and
`memory_reviews` is new. A review increments the owner's `record_revision`,
so saved reports over these views are invalidated as by any record change.
`get_record` and `list_records` answer the same counts per record, group-wide,
as `reads` when the request sets `reads`
(`crates/mash-history/src/history/records/reads.rs`): one grouped query through
the `usage_events_results` index, leaving the dashboard's own reads out of
`asked`.

Schema 33 lets a reviewed pair span two machines, as a pair that
[may conflict](records.md#possible-conflicts) can: `record_reviews` gains
`related_node`, the other record's machine when it is not the row's own (null
for every earlier row), the decision index takes it, and `memory_reviews`
appends `related_machine`. No stored row changes.

Schema 34 adds the nullable `mash.chats.main_project` (bytea, like `project`):
the main checkout indexing read for the chat's folder. It is written with
`ssh_copy` after the canonical chat, outside `ChatRecord`, so neither the chat
fingerprint nor any search view depends on it, and no analytics view exposes
it yet ([records](records.md#chats-by-project)).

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

### Earlier native PostgreSQL concurrent-load measurement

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

### 3. Integration and query tuning

Provision TimescaleDB with PostgreSQL and use it inside the existing bounded analytical
transaction. Preserve SQLx/Tokio writes, logical schema, typed API, Python entry
points, saved reports and visualization contracts. Expose useful executor
diagnostics for unsupported query shapes. Keep extension configuration and memory
limits owned by the service installation.

Profile remaining slow requests by authorization, scope preparation, provenance,
answer execution and service queueing. Inspect protected query plans before
changing indexes, physical projections or query formulations. Require exact
result parity and measured benefit for each optimization, including its effect
on ingestion, updates, deletion and recovery.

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
connections retain their 30-second timeout. Work that handles a whole chat in
one statement (a rewrite's or forget's cascading delete, a full read) sets a
local 10-minute statement limit and a 30-second lock limit: an ingestion
command, a forget, an archive import or export, a machine's retirement, the
startup derivation of a chat's references and reading a chat back for the
search index. A writer sets them only once it holds its machine locks, so
waiting for those keeps 30 seconds. At 30 seconds a large chat's rewrite
failed on every attempt while the disk was busy and held back every upload
behind it. A client names a statement stopped at its limit (SQLSTATE 57014)
apart from a busy or unreachable service.
Failed transactional migrations retain the preceding committed schema.

Every writer of a machine's history, records or receipts takes that machine's
row with `SELECT ... FOR NO KEY UPDATE`, which two writers cannot both hold,
so they serialize as they did with `FOR UPDATE`; retirement's delete still
needs, and waits for, the row's strongest lock. The weaker lock does not
conflict with the `FOR KEY SHARE` a foreign-key check takes, so a usage event
inserted for a machine no longer waits for a long write to that machine.
Usage recording takes its group locks before inserting; a forget deletes the
events naming its chat or memory under the same group lock, so the two stay
ordered.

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

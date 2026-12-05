# ClickHouse history and analytics implementation plan

Proposed implementation plan, 2026-12-05. ClickHouse is the target for the next storage iteration, following the user's preference and priority on analytical throughput. Replacement begins with a bounded correctness and performance prototype. The phases below define the implementation, validation and removal work that follows it.

The foundation is the PostgreSQL service branch `work/postgres-silver`, physical schema 17, described in the linked baseline specification. Its completed ingestion, API, SDK and dashboard work supplies the starting point. The ClickHouse replacement and production cutover are pending. Delivery is tracked in Beads epic `mash-4cph`, with tasks for each phase below. [PostgreSQL baseline](postgres-service.md)

The source inventory contains approximately 1.619 million messages from four machines and roughly 4,920 chats. Exact migration counts and hashes must come from the frozen inventory at cutover.

## Intended result

Mash has one authenticated service, one ClickHouse history database and the existing derived Qdrant search index. ClickHouse owns canonical history, memories, source contributions, durable command receipts, tombstones, analytical facts and search certification. CLI, MCP, dashboard, Python and Raycast continue to reach history through the Mash service.

Retain the six native adapters, stable identities, durable client uploads and checkpoints, typed HTTP contracts, client routing, branch and tool derivation rules, masking, portable NDJSON archives, Python charts and reports, and Qdrant projection logic. Replace the PostgreSQL implementation beneath those entry points and remove its production dependencies, configuration, SQL and deployment requirements as each replacement becomes usable.

The proposed deployment has one active Mash writer process. Concurrent analytical reads continue during ingestion. A small durable server intent journal is proposed to cover writes interrupted between the service and ClickHouse. Its files contain pending delivery state and clear after durable database receipts. They become part of crash recovery and backup procedures. This is a material implementation tradeoff requiring the prototype below.

## Architecture

```mermaid
flowchart LR
  A[Agent histories on each machine] --> B[Native adapters]
  B --> C[Durable client uploads]
  C --> D[Authenticated Mash service]
  E[CLI, MCP, dashboard and Python SDK] --> D
  D --> J[Bounded pending-write journal]
  D --> H[ClickHouse canonical history and analytics]
  H --> Q[Derived Qdrant search index]
  D --> Q
  D --> R[Query results, provenance and charts]
```

A single-machine installation runs the service on loopback. Several machines use
one configured service. Product vocabulary becomes **Mash server**, **history
database**, **search index**, **machines**, **server connection** and **upload
status**. Machine selection filters one canonical history source.

### Work reused and replaced

| Area | Work for the ClickHouse iteration |
| --- | --- |
| Native adapters and delivery | Reuse six-agent parsing, stable identities, masking, bounded uploads, acknowledgements and checkpoints |
| Canonical storage | Replace concrete SQLx implementations in `crates/mash-sync/src/history.rs` and `history/`, including ingestion, records, archives and derived turns/tools |
| Analytics | Replace PostgreSQL execution and scope relations, preserve versioned result/provenance contracts, update the SQL dialect and saved queries |
| Public clients | Exercise typed API, CLI, MCP, Python and dashboard through the replacement store, update database diagnostics and generated contracts |
| Search | Reuse Qdrant projection and retrieval, read projection input from committed ClickHouse generations |
| Operations | Replace database provisioning and migration definitions, add the verified pending-write recovery procedure, rehearse backup and restore |
| Removal | Delete retired canonical stores, snapshot execution, local/shared routing, configuration and fixtures as each replacement passes its public contracts |

## Evidence and limits

Earlier timing runs were contaminated by overlapping benchmark processes. A clean rerun used uniquely owned containers, fresh copies of the frozen logical relations and a reserved measurement window. The accepted run is `mash-ch-d4209f9e7711`, recorded on 2026-12-05. Both engines had a 4 GiB memory ceiling and two-CPU quota. The month selection contained 436,367 messages, 443 chats, 8,570 turns and 180,407 scoped tool calls from four sources.

| Sustained four-reader run | PostgreSQL queries/second | ClickHouse queries/second | PostgreSQL mixed p95 | ClickHouse mixed p95 |
| --- | --- | --- | --- | --- |
| Round 1, PostgreSQL first | 14.28 | 34.62 | 908 ms | 205 ms |
| Round 2, ClickHouse first | 15.06 | 35.11 | 811 ms | 202 ms |

Each engine ran the same nine-query catalogue for at least 35 seconds per round. Every result checksum passed, with explicit numeric normalization for decimal/floating answers. Row counts and projected-row checksums matched across both copies. The ClickHouse query-log audit matched all 2,619 expected timed query IDs, with no foreign or missing IDs. Neither engine reported an out-of-memory event. Both reached their CPU quota. These are isolated engine instances on a shared host.

The observed model-usage query produced one unknown-model bucket, so the catalogue includes a low-cardinality case. Week, full-history and live-ingestion measurements remain part of the production acceptance work. Private raw timings, configuration, source hashes and audit records are retained under the run ID in `mash-artifacts`.

Even clean mirror timings measure engine execution over pre-resolved relations. They exclude authentication, group and machine enforcement, current-generation selection, tombstones, request provenance, service HTTP, full history, writes and recovery. Production acceptance below measures those costs through the actual service.

The benchmark used ClickHouse 25.8.33.6. Current online documentation includes behavior from later releases. The prototype must verify every chosen guarantee and setting on its pinned version. A version upgrade requires rerunning its correctness and performance checks.

ClickHouse supports atomic insertion of one block into one MergeTree table partition and offers filesystem synchronization before acknowledgement. Its multi-statement transactions remain experimental. The proposed visibility boundary uses one small synchronous insert after durable preparation. [Insert guarantees](https://clickhouse.com/docs/concepts/features/operations/insert/transactions)

Built-in insert deduplication retains a bounded window, and a supplied token supersedes payload hashing. Permanent operation identity therefore belongs in Mash's stored receipt and digest checks. ReplacingMergeTree `FINAL` can reconcile versions at query time, while background merges alone provide eventual reconciliation. [Retry deduplication](https://clickhouse.com/docs/concepts/features/operations/insert/deduplicating-inserts-on-retries), [ReplacingMergeTree](https://clickhouse.com/docs/reference/engines/table-engines/mergetree-family/replacingmergetree)

## First checkpoint — bounded prototype

Complete this checkpoint in disposable fixtures before replacing production routes. Use the existing service branch as the behavioral oracle. The prototype exercises one machine installation, two contributing sources sharing a chat, one citation-bearing memory and a second group with overlapping provider IDs.

| Experiment | Passing evidence |
| --- | --- |
| Atomic visibility | Prepare messages, payloads, turns, source membership and memory evidence in separate typed tables. Kill the service between every preparation write and the final commit insert. Every read observes a complete committed contribution with matching provenance. |
| Permanent identity and sequence | Repeat a command beyond ClickHouse's deduplication retention. It returns the original typed receipt and contributes each row once. Reuse its ID with a changed digest and verify rejection. Deterministic canonical rejection consumes its delivery sequence and leaves its checkpoint unchanged. |
| Restart and delayed requests | Delay both a preparation insert and a commit insert until after service restart. Recover from the server journal before new admission. Test an untouched chat, a changed chat, a memory expected-revision conflict and a forget. A delayed request cannot activate an abandoned operation or overwrite a later accepted result. |
| Read contract | Query multiple logical relations at one admitted revision while another operation commits. Counts, selected text, turns, source coverage and reported revision agree. Exercise reader completion and generation cleanup concurrently. |
| SQL containment | Use two groups and selected machine subsets. Attempt access through nested queries, joins, CTE shadowing, quoted identifiers, table functions, query settings, system tables, raw payload tables and unsafe functions. Each accepted query stays within its authorized logical relations and bounds. |
| Forget and physical cleanup | Keep an old write in flight, forget its chat, finish cleanup, then release the delayed write. Logical results and physical storage remain in the promised state. If request fencing cannot establish this, physical completion remains a blocking design issue. |
| Performance | Run the real query catalogue through these exact relations with fresh duplicate parts, corrections and deletes. Compare the complete service path against the optimized PostgreSQL branch under the same resources. |

Model the admission, local-intent persistence, preparation, commit publication, lost acknowledgement, restart, duplicate replay, forget and cleanup boundaries in a small TLA+ model. The delayed-intent and delayed-commit cases must have named failing mutations. Pair each durable boundary with a Rust fault-injection regression and process interruption fixture.

Proceed to replacement after the prototype proves correctness and retains a worthwhile performance advantage. If journal recovery, physical cleanup fencing or SQL scope remains unsound, revise that specific design before expanding the implementation. A passing immutable mirror benchmark alone does not close this checkpoint.

Evaluate operational complexity alongside latency. Record the new durable state,
recovery steps, deployment requirements and owned modules against the baseline.
Keep the journal specific to pending Mash commands and reuse the existing
delivery helpers. The prototype decision must explain how its measured benefit
justifies the added recovery work while meeting the requested codebase
simplification.

## Typed physical schema

Keep the existing logical model of sources, chats, messages, turns, tool calls, memories and evidence. Physical generation IDs let prepared rows remain invisible until their operation commits. Generation IDs are immutable and deterministic for a journaled operation. Provider identity remains scoped by authenticated group and source machine.

The following is the initial schema proposal for the prototype. Its names are internal implementation details and can be adapted to the repository's existing module organization.

| Table family | Identity and contents | Initial engine and ordering |
| --- | --- | --- |
| `command_commits` | Group, operation ID, digest, typed command/outcome, machine installation and sequence result, logical history revision, manifest ID/hash/counts, typed receipt fields | ReplacingMergeTree with immutable full key `(group_id, revision, operation_id)`, one unpartitioned table |
| `source_versions` | Group, machine, provider, source identity/instance, generation ID, operation ID, revision, source digest, discovery scope, reconciliation metadata | ReplacingMergeTree keyed by scope, source identity and generation ID |
| `source_messages` | Exact source contribution membership and source ordering, including copied branch contributions | ReplacingMergeTree keyed by group, machine, source, generation and stable message identity |
| `chat_versions` and `messages` | Canonical chat generation and reconciled messages, stable IDs, branch ancestry, timestamps, role/provider/model facts, coverage and scalar dialogue statistics | ReplacingMergeTree keyed by group, machine, chat, generation and message ID where applicable |
| `message_payloads` | Raw canonical text and opaque payload bytes, masked analytical text, content hashes and lengths | Same immutable identity as its metadata row |
| `attachments` and attachment membership | Preserved attachment identity, content/metadata or existing canonical storage reference, hash, byte length, owning source/message and generation membership | ReplacingMergeTree keyed by group, machine, attachment and generation, with immutable payload references where content is shared |
| `turns` and `tool_calls` | Branch-aware derived turn membership, tool pairing, timing and coverage for that chat generation | ReplacingMergeTree keyed by group, machine, chat, generation and stable derived ID |
| `memory_versions`, `evidence`, and memory links | Record revision, lifecycle, complete evidence fingerprints, citations, confirmations and supersession relationships | ReplacingMergeTree keyed by group, record, generation and child identity |
| `source_heads`, `chat_heads`, `memory_heads` | Typed mappings from domain identities to prepared generation IDs, operation ID and revision, including retired/deleted state | ReplacingMergeTree keyed by domain identity and operation ID, retaining historical head entries until safe cleanup |
| `forget_tombstones` | Durable deletion scope, source/chat identities, source-instance exclusions and operation revision, with minimal metadata required to reject resurrection | ReplacingMergeTree keyed by scope and tombstone identity |
| `upload_chunks` and upload state | Bounded staged source input, chunk IDs/digests, counts, parser/schema version and receipt-linked state | ReplacingMergeTree keyed by machine installation, source upload and chunk identity |
| `projection_certificates`, cleanup state and schema state | Exact committed revision and recipe for Qdrant, typed cleanup progress, migration version/checksums | Small typed tables with immutable operation identities |

Every prepared head row references the operation that makes it visible. An exact reader first restricts head rows to committed operations at its admitted revision, then chooses the latest head for each domain identity. It joins facts only by those selected generation IDs. ReplacingMergeTree is used to remove byte-identical retry duplicates. Including the generation or operation identity in the key prevents merges from discarding a version still needed by an admitted reader. Manifest validation rejects a generation identity whose payload/hash differs from the journaled content.

Start small control tables without partitions. Prototype fact tables with a stable bounded chat hash partition, for example 16 buckets, and the ordering above. This keeps corrections and exact retries for one identity in one partition and avoids per-chat or per-machine partition growth. Compare a chronological layout only if the real catalogue demonstrates a material benefit. The benchmark's current source/chat/ID ordering provides the initial reference. Freeze partition keys after the prototype, because changing them is a physical data rewrite.

Use concrete typed columns for known values. Preserve extensible provider vocabularies with the existing unknown-value representation. Store canonical timestamp precision and unknown values exactly, and expose explicit coverage for unavailable analytical timestamps. Preserve nullability in counts and durations. Reuse the current `dialogue_characters`, `has_dialogue`, model attribution, warning flags and projection-presence semantics, including their established whitespace and Unicode behavior.

ClickHouse `String` accepts NUL and arbitrary bytes. Store canonical text and opaque JSON as byte-preserving String values and round-trip them through typed Rust records. Retain masked analytical content separately and preserve its documented NUL representation. JSON subcolumns can be added only as derived queryable facts, because the JSON type collapses absent properties and explicit null. [String](https://clickhouse.com/docs/reference/data-types/string), [JSON](https://clickhouse.com/docs/reference/data-types/newjson)

## Command preparation and one visible commit

The public `UploadReceipt` and command semantics remain authoritative. Add concrete helpers for the existing command variants in their owning modules. The service validates and constructs typed rows for each command.

1. Authenticate group, machine and installation from the credential. Under the service writer gate, resolve an existing receipt by operation ID. Matching digest returns its stored result. A conflicting digest fails. Validate the expected delivery sequence, source instance, memory revision and tombstones.
2. Before issuing any database write, durably record an `Accepted` entry in a private server journal using atomic creation/rename, file synchronization and directory synchronization. Include the exact command input, operation ID/digest, revision reservation, expected base state, deterministic generation IDs and sufficient bounded replay data or references. The reconciliation outcome is still undecided at this stage. Reuse the client delivery machinery where its guarantees match. Journal storage has a configured byte limit and applies backpressure before admission.
3. Prepare the operation's typed source, canonical, derived, head and evidence rows in bounded batches. Each batch has stable identities, counts and hashes. Await synchronous durable inserts. Exact retry handling is independent of ClickHouse's finite insert-deduplication window.
4. Verify the prepared manifest with typed count/hash checks, required metadata/payload pairing and attachment references. Persist a `Prepared` journal entry containing the final accepted or rejected outcome, complete typed receipt, consumed sequence result, manifests and immutable commit-row bytes. Synchronize it before sending the commit. Write one `command_commits` row in one synchronous block, with `async_insert=0` and the selected durable filesystem setting. That row contains the receipt, sequence result, outcome, revision and references to already-durable manifests. Its acknowledgement makes the entire logical operation visible.
5. Persist acknowledgement progress in the local journal before pruning its replay payload. Retain metadata for every unresolved earlier database attempt until it is drained or fenced. Return the typed receipt. The client writes its acknowledged checkpoint before discarding its own pending payload. A lost HTTP response is resolved by receipt lookup or an identical retry.

Keep the commit row at a fixed small bound, initially proposed as 64 KiB serialized, subject to fixture verification. Its manifest ID, hashes and counts reference typed prepared rows, so a command touching many chats or memories does not enlarge the commit row with an unbounded array. Existing request and source-chunk bounds remain in force. A manifest exceeding an operation bound is rejected before publication or prepared through the existing bounded command lifecycle. Publication itself stays one row.

An operation rejected by reconciliation still gets a durable typed rejected commit with its consumed machine sequence and original digest. It references no activated canonical head changes, and its receipt does not advance the ingestion checkpoint. Orphan preparation is eligible for cleanup. Preserve the current distinction between protocol/authentication errors and accepted commands with deterministic rejected outcomes.

Begin and append acknowledgements publish staged progress only. SourceCommit publishes the fully reconciled source contribution, affected chat generations, turns and tools, and the staged-state retirement together through the single commit row. A completed scan retires sources only within its authoritative discovery scope. Unknown or absent native timestamps retain their existing interpretation.

## Writer admission and recovery

One OS lock on the persistent server state directory admits one Mash writer process. Only this process holds database write credentials. The initial implementation serializes canonical mutation decisions. Native parsing and bounded analytical reads remain concurrent. After correctness is established, preparation may run outside the gate when the final gate checks the exact affected base revisions and recomputes on conflict.

The journal is required before the first database write. A ClickHouse intent insert can itself complete after restart. The journal records that uncertainty before the request leaves the process and lets recovery resolve it under the OS lock. Logical revision numbers come from the durable journal sequence and committed database maximum under the OS lock, with pending reservations retained through recovery. Epoch identifiers provide diagnostics and provenance only.

On startup, hold admission closed, validate schema and journal integrity, then examine every pending journal operation in order. If a matching terminal receipt exists, reconcile its local acknowledgement state. For an `Accepted` entry without `Prepared`, resume deterministic derivation and validation from its admitted base state, then persist its decided outcome. An operation with a `Prepared` entry replays exactly its recorded rows and commit bytes. Only a synchronized `Prepared` entry may issue a commit insert. Resolve all conflicting pending work before admitting a newer command. An old request arriving later can then only repeat an operation that recovery already completed at its original revision.

This must cover a delayed operation on an otherwise untouched entity. Merely choosing the largest version is insufficient because an abandoned old write could otherwise become that entity's only visible version. The prototype must prove that every operation capable of publishing has a journal entry recovered before new admission. A missing, corrupted or mismatched journal is a recovery error. Restore it together with ClickHouse or resolve its pending operation set through the controlled recovery procedure before accepting writes.

Concurrent memory edits both naming revision R are serialized against committed state. One may produce R+1. The next receives the existing typed conflict result. Preparation for a stale memory edit cannot become visible through a late commit. Memory body, evidence, links and record revision share one operation publication.

All pending writes have explicit query IDs and bounded client/server execution limits. A successful replay response alone does not prove that an older equivalent HTTP request has ended. The prototype must establish a database-side drain/fence for physical cleanup. If the pinned server cannot provide that guarantee for uncertain in-flight requests, the bounded single-server recovery option is a controlled ClickHouse restart before replay and cleanup. That interruption and ownership requirement must be reviewed before adopting it. A remote independently managed ClickHouse instance would require an equivalent verified fencing contract.

## Reconciliation, derived state and generation cost

Preserve source contributions independently from canonical message identity. Replacing or removing one source re-runs the existing deterministic reconciliation across all surviving contributions for each affected chat. Copied branch identities and ancestry follow the same rules as the validated migration and current service. Browsing, analytics, search and export all read the resulting canonical chat generation.

Run the existing pure turn and tool-activity derivation over that canonical result. Publish messages, metadata, payloads, turns, tool calls and chat-level coverage together. Preserve incomplete tool pairs, missing durations, model provenance and stale memory evidence. Test source removal when another source still supplies the same message.

The simplest prototype writes a complete new generation only for affected chats and changed source contributions. Unchanged chats retain their heads. A long active chat may still be rewritten repeatedly. Measure bytes written per newly ingested message, retained generations, merge time and commit latency using a real long-chat replay. If this cost is unacceptable, test immutable message payload references plus generation membership before committing the physical design. Keep the existing domain tables and stable IDs through that refinement.

Retain old generations until every admitted reader that can reference them has finished. Use a small in-process revision/reference guard associated with the existing request deadline. Cleanup consults that guard and deletes only unreferenced superseded generations. Ordinary cleanup also drains or fences outstanding retry inserts for those generations before claiming physical completion. A delayed duplicate insert must not silently repopulate already-cleaned storage. Requests after restart receive a fresh admitted revision. Exports keep their guard for the bounded stream lifetime. Analytical requests read the canonical database directly and carry only their admitted revision and selection metadata.

## Exact reads, analytics and provenance

Every history, export and analytical request admits one committed revision before reading facts. The service chooses it and attaches a reader guard. All generated domain relations filter committed operations to that revision, resolve heads there, apply relevant tombstones there, and select matching fact generations. The returned provenance names that same revision, machine selection, source coverage and logical schema version. Ordinary writes preserve the admitted reader's consistent state. Forgetting cancels or drains affected readers before reporting completion, so an older reader cannot deliver forgotten content after that acknowledgement.

Resolve the small commit/head metadata once per request or in a revision-keyed in-memory cache invalidated by a new commit. Benchmark both to avoid rebuilding a large membership relation for every subquery. The cache contains metadata and is reconstructible from ClickHouse. It has bounded memory and cannot certify a newer revision than it actually represents.

Queries over multiple logical relations use this one admitted context for every relation. Enable the pinned release's shared-table-snapshot setting and test repeated table references, while retaining the explicit committed cutoff needed for separately prepared tables. [SELECT snapshots](https://clickhouse.com/blog/clickhouse-release-25-06)

The current public logical relations are `sources`, `chats`, `messages`, `turns`, `tool_calls`, `memories` and `evidence`. Preserve their identities, coverage, warnings and useful columns. The current schema format version is 1. Explicitly version the SQL dialect transition and any necessary type representation changes. Update saved generated queries and documentation to ClickHouse SQL. Inventory user-saved queries during migration, convert and verify each supported query privately, and retain the original definition with a clear migration error where conversion is unresolved.

The following query uses confirmed columns from the existing logical contract and runs within the caller's API scope. It requires no query parameters.

```sql
SELECT
    role,
    count(*) AS messages,
    sum(dialogue_characters) AS dialogue_characters
FROM messages
GROUP BY role
ORDER BY role
```

The published message timestamp is nullable `created_at`. Preserve the API's named `$name` scalar parameter convention and bind its validated values through the ClickHouse driver. Date scopes ordinarily come from `AnalysisScope(start=..., end=...)`, retaining explicit undated provenance. Test Unicode length, whitespace-only dialogue, null timestamps, empty aggregates, integer/decimal division, nullable joins, timezone boundaries, median/quantile semantics and ordering against the independent oracle. Use exact aggregates for contract-equivalent queries unless the user explicitly selects approximation.

## Arbitrary read-only SQL

Keep arbitrary SELECT expressions over the supported logical schema. The service parses one statement, validates its relation and function capabilities, and substitutes each allowed logical relation with the server-generated scoped relation described above. Query text cannot supply group identity, change the machine subset or select a different committed revision. Reserved relation names, nested CTEs, aliases and qualified identifiers require AST handling and adversarial tests.

Use a dedicated analytical database identity for each authenticated group, with fixed group row policies and read grants restricted to masked analytical facts and required control metadata. Raw canonical payload columns stay outside that identity's grants. Enforce machine selection and the admitted revision in the generated relations as an independent service boundary. The exact interaction between generated relations, ClickHouse grants and row policies is part of the prototype.

Set `readonly=1`, `join_use_nulls=1` for the logical SQL contract, restricted privileges, fixed resource settings and explicit denial of file/network table functions, executable functions, backup/restore, DDL, mutations, unsafe dictionary sources and administrative/system data. Preserve existing supported analytical capabilities through the dialect change. The documentation warns that readonly alone does not forbid privileged BACKUP and that row policies depend on read-only access. [Query permissions](https://clickhouse.com/docs/concepts/features/configuration/settings/permissions-for-queries), [Row policies](https://clickhouse.com/docs/reference/statements/create/row-policy)

Bound threads, per-query and per-user memory, scanned rows/bytes, rows/bytes returned, execution time, concurrent requests and complete service time. Lock settings that enforce scope and bounds. Return a typed failure on execution or aggregate overflow. Preserve the existing explicitly marked row-truncation behavior where the API permits bounded result lists. Buffer bounded responses until final query success because a streaming database cursor can fail after yielding rows. Keep query IDs for cancellation and sanitized diagnostics. [Settings constraints](https://clickhouse.com/docs/concepts/features/configuration/settings/constraints-on-settings), [Query bounds](https://clickhouse.com/docs/concepts/features/configuration/settings/query-complexity)

## Forgetting and physical removal

A forget operation prepares its tombstones, source/chat head retirements, cited-memory revisions, evidence invalidation and report invalidation, then publishes them with its receipt in one committed operation. New reads exclude the forgotten scope as soon as that operation becomes visible. Preserve the current minimal count and sequence metadata used to drain late upload chunks while discarding their sensitive payloads.

Every preparation and replay checks the committed tombstone policy. A previously pending pre-forget command is recovered before the forget is admitted, then superseded by the forget. A client replay after forgetting receives its original receipt or the established rejection/drain result and cannot create fresh source instances that restore the forgotten chat.

After visibility changes, cancel affected readers or drain them before acknowledging forget completion. Reject any affected result still pending delivery. Drain/fence older writes, delete canonical/source/staging payloads, unreferenced attachments and cited memory data, remove Qdrant points, invalidate report artifacts and confirm physical cleanup. Preserve attachment content still referenced by surviving authorized history. Maintain durable typed cleanup progress so restart resumes the same operation. Retain only the minimal receipt/tombstone metadata needed for identity and replay protection.

ClickHouse lightweight deletion provides a visible deletion mask while bytes can remain until merging. Physical completion therefore needs an explicitly monitored delete mutation or equivalent verified removal, including old and detached parts and owned backups according to the backup policy. A timed-out mutation remains pending. Model its effect and inspect persisted state after recovery. [DELETE](https://clickhouse.com/docs/reference/statements/delete), [Delete mutations](https://clickhouse.com/docs/reference/statements/alter/delete)

## Qdrant projection

Reuse dialogue-only document generation, embedding recipes, cosine retrieval, BM25, RRF, reranking and bounded protobuf publication. Read canonical projection input at an admitted committed revision. Keep service projection admission across its Qdrant writes and certification.

Publish a certificate only after all required writes complete and verification succeeds. The certificate records the exact history revision, scope and recipe. Search readiness requires equality with the current history state. A newer correction or forget immediately invalidates an older certificate. Partial Qdrant mutations leave a visible pending projection and remain replayable from ClickHouse. Preserve compatible cached vectors when the relevant input and model recipe match.

## Archive admission and migration

Archive import first prepares and validates all bounded rows. At the final writer gate, require the same untouched-target condition as the current implementation. Import and first native ingestion compete at this boundary, so exactly one may claim that state. Publish the entire archive's prepared heads, receipts and digest through one commit record. Failed validation and losing admission leave the prepared rows invisible.

Keep the one-off legacy migration tool outside the product, its manifests and dependency graph. Read the original SQLite safe copies or the independently validated PostgreSQL migrated copy according to a frozen inventory. If PostgreSQL accepted writes after that inventory, reconcile those additions before cutover. Record source provenance and supported schema versions, decode canonical packed text privately, and preserve IDs, raw hashes, branches, membership, attachments, memories, citations, tombstones and coverage.

Load bounded idempotent batches into a fresh ClickHouse database. Verify full row counts and canonical hashes, sampled decoded content, source contribution reconciliation, turns/tools, memories/evidence and the query catalogue. Run migration restart tests. Produce the final reconciliation report before changing endpoints. Keep original copies recoverable until explicit cleanup.

Before ClickHouse accepts new writes, rollback can restore the old endpoint. After new writes, rollback requires their validated export or reconciliation. Record the first new committed revision in the cutover evidence. Preserve the released archive format and validate imports/exports through the normal service endpoints.

## Backup, restore and schema changes

Use ClickHouse's native database backup to an allowlisted disk owned by the installation. For a first dependable backup procedure, pause writer admission, finish or preserve pending journal operations, record the committed revision, and capture the database plus server journal/configuration manifest. Keep credentials outside portable archives. Backups preserve sensitive canonical history and need the existing private artifact policy. [Native backup](https://clickhouse.com/docs/concepts/features/backup-restore/local-disk)

Restore into a disposable installation, recover the journal, validate counts and hashes, and rebuild or revalidate Qdrant. Exercise interrupted backup, missing journal, corrupted manifest, newer-schema rejection and post-forget restoration policy. A backup that predates a forget cannot be silently promoted into an active installation that acknowledges that deletion.

Replace SQLx migrations with a small ordered ClickHouse schema migration list under the existing service migration admission. Store version and checksums. Inspect actual table definitions before applying or resuming idempotent DDL, because ClickHouse DDL does not provide the old migration transaction. Unsupported future versions fail before writes. Status, doctor and service liveness checks remain read-only. Keep schema evolution specific to the typed tables.

## Rust, Python and API integration

Use the official async Rust `clickhouse` client with typed serde rows, pooled HTTP, explicit TLS configuration, parameter binding, deadlines and bounded streaming. Pin the verified crate version in Cargo.lock. Keep schema validation enabled initially. Complete bounded inserts with their explicit end call and reject any ambiguous outcome until the operation protocol resolves it. The official client documents these batch and cursor semantics. [Rust client](https://github.com/ClickHouse/clickhouse-rs)

Replace concrete SQLx history implementations in `mash-sync/history*`, including histories, ingestion, records, archives and analytics. Retain DTOs and typed application clients. Remove PostgreSQL-specific pools, row mappings, migrations, SQL authorization functions, JIT settings, bytea conversion, error matching and fixtures as their ClickHouse replacements pass the public contract tests.

Preserve `from mash import insights`, `connect(...)`, `Session.sql(sql, params, limits=..., cancel_event=...)`, `.tables()`, `.describe()`, `.revision()` and `.dataset()`. Python continues to use the authenticated Mash HTTP API and receives typed columns, rows, truncation status, provenance and warnings. Topics and clusters keep their bounded canonical selections, local embeddings, sampling, seeds and cancellation. The SDK's `executable`, config, nodes and scope parameters retain their established compatibility behavior where required by callers.

Regenerate OpenAPI and TypeScript contracts where the schema or dialect metadata changes. Preserve Raycast's released command fields and links. Exercise CLI, MCP, SDK, dashboard, exports and deep links against the real ClickHouse service. Update displayed diagnostics and provisioning to name ClickHouse while retaining the single history-source vocabulary.

### Python query and chart

The existing Python entry point and chart API carry through the replacement.
This example uses existing logical columns and a query supported by both the
baseline and proposed dialect. It illustrates the intended ClickHouse-backed
surface.

```python
from mash import insights

with insights.connect() as mash:
    activity = mash.sql(
        """
        SELECT agent, count(*) AS conversations
        FROM chats
        GROUP BY agent
        ORDER BY conversations DESC
        """
    )

activity.chart(kind="bar", x="agent", y="conversations").save("activity.html")
```

The configured Mash connection supplies authorization. Session machine/date
selection also applies to the SQL query. Results retain source revision,
coverage and warnings. Numerical topic and cluster analysis receives a bounded
canonical dataset through the same service.

## Deployment and resource bounds

Provision Mash, ClickHouse and Qdrant through the existing installation and Compose foundation. Reproduce the benchmark on 25.8.33.6 during the prototype, then select a currently supported production release and pin its full version and immutable image digest after verification. Repeat the correctness and performance checks if that release differs. Pin the official Rust client and keep an explicit minimum compatible server version. [Docker versions](https://clickhouse.com/docs/get-started/setup/self-managed/docker)

Use disk-backed volumes for ClickHouse data, the server journal and backups. Retain named ownership and uninstall behavior. Bind database ports to the private service network or loopback, keep credentials server-side, disable the unauthenticated default identity, and expose only the Mash API to clients. Health checks distinguish process liveness, schema compatibility and application readiness.

For reproducible acceptance, cap ClickHouse at 4 GiB and two CPUs, with two query threads and a 1 GiB per-query ceiling as the initial comparison profile. Bound the total concurrent-query memory below the container ceiling, allowing merge/cache overhead, and record the actual effective settings. Qdrant and test processes receive separate explicit limits. Xenia workloads use `agent-test`, and Docker containers retain their own memory/CPU caps and disk-backed volumes. Production defaults follow the measured resource envelope.

Include ClickHouse and journal lifecycle in fleet operations, doctor, upgrades, restore and uninstall. Validate Linux server deployment and the supported macOS/Windows local installation story. The existing thin desktop shell keeps loading the dashboard. ClickHouse platform packaging and any required runtime dependency are part of the delivery checklist before replacing first-run instructions.

## Proposed performance acceptance

These are proposed starting budgets for review. The user has prioritized analytical throughput without selecting exact latency objectives.

| Workload under the 4 GiB/two-CPU profile | Proposed initial budget |
| --- | --- |
| Each week/month analytical query and the mixed catalogue, four concurrent readers through Mash API | Per-query and mixed-workload p95 at or below 500 ms, no correctness or timeout failures |
| Each full-history analytical query and the mixed catalogue, four concurrent readers | Per-query and mixed-workload p95 at or below 1.5 seconds, every supported query within five seconds |
| Sustained month catalogue | At least 20 completed queries/second through the protected service path |
| Concurrent ingestion | Each query's p95 and the mixed-workload p95 grow by no more than 25% under a reproducible four-machine replay at observed peak and four times observed peak |
| Ordinary memory mutation during analytical load | p95 at or below 500 ms, with exact conflict behavior |
| Normal incremental source publication | p95 within two seconds after its bounded payload is ready, with separately reported long-source cases |

Record p50, p95, p99, throughput, queueing, errors, database and service CPU/RSS, bytes read/written, part count, merge backlog, journal bytes and storage growth. Separate preparation, authorization/head resolution, database execution, transport, SDK conversion and rendering. Include warm and cold starts, long active chats, nullable metadata, text-heavy queries, fresh unmerged corrections, deletes and repeated retries. Run serial, four-reader and sustained reader-plus-writer schedules with fixed seeds and query-result caching disabled for comparison.

Measure exact row/result parity against independent reference answers. Averages and percentages need explicit numeric tolerances and types. Counts, identities and deletion effects remain exact. Capture source revision and hashes without uploading private rows. Recheck end-to-end budgets after each relevant schema/query change. Final acceptance includes one stable full-history run with concurrent writes and the complete production authorization path.

## Delivery phases and dependencies

| Phase and task | Deliverable | Required validation |
| --- | --- | --- |
| 0. `mash-4cph.9` Review and prototype | Resolve journal/fencing, one-row visibility, exact queries and SQL containment. Freeze typed schema and measurable budgets. | Bounded model, fault injection, process failures, adversarial SQL and real protected-query benchmark |
| 1. `mash-4cph.10` Schema and Rust store | Typed tables, ordered migrations, server journal/recovery, receipts and canonical readers | Disposable ClickHouse contracts, byte fidelity, schema rejection, restart and reader-GC fixtures |
| 2. `mash-4cph.11` Ingestion and reconciliation | Existing upload commands, machine sequencing, source contributions, turns/tools and deterministic rejections | Existing public ingestion suite plus property sequences, four-machine replay and delayed-request cases |
| 3. `mash-4cph.12` Memories, forgetting and archives | Revision conflicts, evidence/link consistency, deletion cleanup and untouched-target import | Concurrent edits, source removal, old replay, process interruption, physical purge and archive round trips |
| 4. `mash-4cph.13` Analytics and Python | Seven logical relations, dialect metadata, scoped arbitrary SQL, direct SDK queries and canonical selections | Full Python suite, Ruff/ty for affected code, query parity, saved-report migration, scope attacks and performance budgets |
| 5. `mash-4cph.14` Search and clients | Qdrant certification, all CLI/MCP/dashboard routes, status/events and contract regeneration | Search fault/replay contracts, CLI/MCP integration, Raycast contract and dashboard browser acceptance |
| 6. `mash-4cph.15` Provisioning and migration | Pinned deployment, resources, backup/restore, private historical import and cutover report | Offline local use, remote clients, restore drill, complete canonical parity and supervised cutover rehearsal |
| 7. `mash-4cph.16` Simplification and completion | Remove retired PostgreSQL/SQLite canonical/DuckDB runtime branches and obsolete configuration/docs | Dependency and entry-point audit, focused Rust checks, required frontend checks/visual baselines, one release-batch validation and final full-history benchmark |

Phase 1 follows the prototype decision. Phases 2 and 3 build on its command and read contracts. Analytics work may proceed once exact logical reads and scope are settled. Search/client completion follows canonical mutation behavior. Cutover waits for all public entry points, restore and real-data parity. Preserve passing validation receipts and use the repository's focused `just iterate` workflow during implementation. Run protocol checks for the new durable boundaries, the full Python suite for Python changes, and all required dashboard checks for frontend changes. Commit and push focused validated work under the repository completion policy.

## Completion audit

The production dependency graph contains one ClickHouse canonical implementation and the existing Qdrant projection. Superseded PostgreSQL SQLx features, migrations, Compose services, secrets, port settings, database-specific helper functions, migration fixtures and documentation are removed. Native agent SQLite readers remain with their required Rusqlite dependency. Historical conversion tools stay outside the shipped product.

Every normal public route operates against ClickHouse with stable identity, exact committed visibility, permanent receipts, sequence handling, scoped analytics and recoverable forgetting. The server journal has explicit bounded retention and verified recovery. Original canonical history and archives match independent hashes. Full-history analytics meets the reviewed budgets under concurrent ingestion. The final report names any remaining supported-platform limitation, accepted resource tradeoff or unmet budget before production cutover. Timing estimates follow the prototype result, since request fencing and exact-query overhead can materially change the implementation.

## Decisions to resolve in the prototype

- Verify the bounded journal and delayed-request fencing procedure, including the operational cost of any controlled ClickHouse restart.
- Choose generation granularity from long-chat write amplification, exact read performance and retained storage.
- Confirm the scoped SQL implementation and pinned ClickHouse version against adversarial queries and current-state joins.
- Review the proposed latency, throughput and resource budgets against the complete service measurements.
- Validate the supported local installation path on Linux, macOS and Windows before changing setup instructions.

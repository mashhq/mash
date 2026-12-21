# Architecture

[Documentation](../README.md) · [Project home](../../README.md)

## System map

The CLI, stdio MCP server and dashboard call one typed application core.
Every history operation reaches the configured Mash service, including a
loopback installation. The service owns PostgreSQL canonical history and
Qdrant search views. Docker Compose starts these three services with private
storage networking and persistent disk volumes.

The desktop app loads the dashboard. Raycast invokes the CLI through its
versioned compatibility contract. The watcher runs in a separate
`mash index --watch` process, and the plugin's SessionStart hook starts a
throttled one-shot index. Dashboard setup launches a separate index process.

Provider adapters read native agent histories without writing to them.
Rusqlite is used for provider-owned SQLite inputs and bounded parser scratch
storage. Parsed chats, messages, tool activity and ancestry enter a private
durable client delivery queue. That queue retains pending commands,
acknowledgements and source checkpoints.

The service applies bounded ingestion commands to PostgreSQL. Each accepted
command and its replayable receipt commit in one transaction. Source attempts
become visible only when committed. A completed authoritative scan can remove
missing contributions, while a failed or incomplete scan retains prior history.
Turns are derived from canonical messages after writes.

Search materialization follows the canonical commit. Qdrant stores searchable
dialogue and compatible vectors, with revision-bound certificates. Tool bodies
and attachments remain canonical context. Service replay can rebuild views
without opening provider files.

Search clients compute query embeddings and call the authenticated service.
Candidate fusion and bounded reranking use the common application core.
Windows tries its managed GPU worker first, with Windows ML and then DirectML.
The CPU handles searches while the worker is unavailable and is the default elsewhere. Configured
embedding or reranking workers use the existing authenticated, bounded
inference contracts. Experimental Core ML reranking requires explicit
configuration.

The dashboard and MCP both send Mashy questions to the authenticated Mash
service. The server owns the model key, lookup allowlist, and request and spend
limits. Follow a question through the [Mashy walkthrough](mashy-flow.md).

## Insights analysis and charts

Analytical SQL executes on PostgreSQL through versioned logical views. The
service validates a bounded read-only query, binds parameters and the
authorized group/machine context, and returns source revisions and coverage.

A separate `mash_analytics_reader` login and pool enforce the analytical
privilege boundary. Protected backend context selects the authorized group,
machines and scope. Security-barrier views expose masked logical data.
Arbitrary SQL cannot grant itself access by changing session variables.
The query language clients share (builder, SQL checker, datasets) lives in
`crates/mash-protocol/src/analytics/`, and its execution in
`crates/mash-history/src/history/analytics/`.

The Mash server handles bounded numerical datasets, analysis and chart
validation. Historical NMF and LDA results retain their original provenance.
Results carry rows, provenance and an optional renderer-neutral `ChartSpec`
in `visualization`. The typed contracts live in
[`mash-protocol`](../../crates/mash-protocol/src/insights/). The dashboard
and MCP activity app share a Svelte renderer. Follow the
[Insights walkthrough](insights-flow.md) from SQL to a rendered chart.

## Code organization

The [generated Rust crate map](crate-map.md) lists workspace packages and
their direct dependencies. Run `just architecture-check` to validate the
map, local links in this guide and the walkthroughs, and selected dependency
and wiring boundaries. After changing a crate dependency or description,
run `just architecture-check --write` and commit the regenerated map.
CI suggests a walkthrough review when its entry points change and the guide
is untouched. The prompts are advisory and the structural checks are required.

CLI argument handling lives in `cli/`, stdio MCP in `crates/mash-mcp/`,
and dashboard routes in `crates/mash-dash/`. They construct typed operations
from `app/core/models.rs`. MCP calls the core directly.

`mash-server` has its own process arguments in `crates/mash-server/src/cli.rs`,
so the `mash` program never links the service.
`crates/mash-server/src/routes.rs` owns the authenticated Axum route table
and generated OpenAPI surface. Configuration is validated before backend
initialization and listener startup.

Parsing and local model inference run on blocking workers. HTTP, SQLx
PostgreSQL and Qdrant I/O are awaited. Mutation admission, machine ownership
and durable-write ordering are explicit boundaries. See the
[protocol models](../../protocol/README.md).

## Modules

- `crates/mash-model/` owns shared roles, providers, tool activity, masking,
  progress, errors and platform plumbing.
- `crates/mash-ingest/` owns canonical history models, concrete provider
  readers, source discovery, normalization and bounded ingestion commands.
- `app/core/indexing.rs` selects providers and delegates scans to
  `crates/mash-protocol/src/delivery/scan.rs`.
- `crates/mash-protocol/src/delivery/` owns pending uploads and acknowledged
  source checkpoints.
- `crates/mash-history/src/history/` owns canonical PostgreSQL transactions,
  source contributions, reads, memory, archives and analytics.
- `crates/mash-protocol/src/shared/client/` owns authenticated service calls.
  `crates/mash-history/src/store/` composes canonical history and search
  refresh. Only the service (`mash-server`) depends on `mash-history`; every
  client reaches history through `mash-protocol`.
- `crates/mash-host/` owns the service on this computer: the native service
  owner, the Compose launcher and service registration.
- `crates/mash-server/src/insights/` owns native analysis, chart validation and
  saved report handling. `crates/mash-server/src/assistant/` owns Mashy and
  the model gateway, which uses the bounded model client in `crates/mash-llm/`.
- `crates/mash-storage/` owns shared history, memory and retrieval types and
  query contracts. The PostgreSQL implementation lives in `mash-history`.
- `crates/mash-search/src/views/qdrant/` owns typed REST reads/setup, bounded
  gRPC document writes, collection validation and dense/BM25 retrieval.
- `crates/mash-search/src/views/materialize.rs` prepares canonical dialogue,
  reuses compatible vectors and performs bounded document writes. Its caller
  owns canonical snapshots and final certification.
- `crates/mash-integration/src/indexing/` exercises native ingestion through
  `mash-app`'s core against real service fixtures. `crates/mash-history/src/qdrant/tests/` covers canonical-to-search recovery.
  PostgreSQL transaction tests live beside the history code in `mash-history`.
- `cli/tests/` covers process-level CLI contracts and
  `crates/mash-server/tests/` covers real HTTP service boundaries.

Keep assertions in individual tests and reuse concrete setup where fixtures
repeat. The [development guide](development.md) describes the crate boundaries.

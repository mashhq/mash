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
The default reranker runs on CPU. Configured embedding or reranking workers
use the existing authenticated, bounded inference contracts. Experimental GPU
reranking workers require explicit configuration.

The dashboard assistant calls only the configured OpenAI-compatible service.
Its fixed read-only lookup tools pass through the same core and output masking.
The key stays in the dashboard process.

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

The Python package in `insights/` calls this service contract. It handles
bounded numerical datasets and topic analysis, and checks each chart hint
against its rows; it draws nothing. NMF and LDA fitting is retired; their
historical results retain their original provenance. Optional BERTopic uses
canonical embedding batches while the shared-topic consumer is integrated.
Each chart result carries a renderer-neutral hint (`ChartSpec`, returned as
`visualization`) that each surface draws itself: the dashboard draws every
kind on LayerChart (`dashboard/src/components/ChartView.svelte`, with rows
worked out in `dashboard/src/lib/chartView.ts` and `chartData.ts`) except word
clouds, which it lays out and draws as SVG itself (`dashboard/src/lib/wordcloud.ts`),
and it places the cluster map's regions itself (`dashboard/src/lib/mapRegions.ts`).
It reads no Vega or Vega-Lite definition. Source identities,
revisions and coverage remain attached to analyses and exports. The
[SDK reference](../../insights/README.md) owns the analytical and chart-hint
contracts.

## Code organization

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
  owner, the Compose launcher and Insights installation.
- `crates/mash-llm/` owns the model client the service's gateway, annotation
  and the dashboard's assistant share.
- `crates/mash-storage/` retains common history, memory and retrieval data
  models used across those layers.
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

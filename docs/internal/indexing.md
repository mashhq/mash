# Indexing and models

[Documentation](../README.md) · [Project home](../../README.md)

## Refresh or include older history

```sh
mash index
mash index --all-history
```

The first uses configured providers and age limits. The second admits sources
of every age for this run. `--provider codex` limits the pass to that provider.
`--reread` and `--full` force native source recapture. Continuous updates
use the separate [watch process](../synchronization.md).

Indexing reads native provider files, validates stable captures and sends
bounded source commands to the configured Mash service. The client keeps
private pending uploads and acknowledged checkpoints beside its configuration.
The service commits canonical history in PostgreSQL before refreshing Qdrant.

## Enable semantic search

The Compose starter uses lexical search. Dense views require explicit model
installation on the service host and compatible query models on clients.
Set the server's `[views.build] representations = "lexical-and-dense"` and
activate/replay the views as described in
[Compose semantic setup](../../deployment/compose/README.md#semantic-search).
The client's `[views.query] intent = "related-discussion"` selects semantic
search by default.

Word and dense readiness are separate. A failed view refresh preserves committed
canonical history and leaves the affected search capability unready.
Repair the reported model or worker failure and retry the refresh.

Lexical retrieval supports flexible prefixes and conservative typo correction
through the common Qdrant engine. `strict`, `prefix` and `typo` select
narrower match modes. Quoted queries preserve literal spelling and numbers are
never expanded. Vocabulary work is bounded and scoped by metadata filters.
A budget error calls for narrower filters or strict matching.

## Indexing and recovery

CLI/MCP reads never ingest history or migrate the service schema. Canonical
metadata, transcript, attachment and archive reads use PostgreSQL independently
of search readiness. Service startup owns schema migration.

Each delivery queue binds one endpoint, group and machine identity and admits
one client writer. Commands are sealed before upload and retained until their
acknowledgements are durable. Keep this identity and pending state across
restarts. An uncertain request is reconciled with its existing command identity.

PostgreSQL serializes same-machine mutations. Source attempts stage separately
until a commit validates their final messages and ancestry. Rejected or
incomplete scans retain prior contributions. A completed authoritative scan
can remove missing source contributions without deleting unrelated copies.

Search materialization reads the committed canonical revision. It compares
prepared dialogue and recipe inputs to reuse compatible vectors and performs
bounded Qdrant writes before certification. A failed refresh leaves an explicit
stale state. `mash-server --replay-views` rebuilds from retained canonical
history without rereading native files or repairing source scan coverage.

Indexing emits structured progress on stderr and a final JSON result on stdout.
Progress counters describe the current stage. The final result records source
errors, malformed records and acknowledged delivery. An incomplete pass requires
a retry after its reported cause is repaired.

Malformed sources contribute no partial readable fragments. Their previous
complete source state remains retained, while independent healthy sources can
advance. Diagnostics identify provider, source location, record line/column and
error category within a bounded sample. Tracing substitutes source fingerprints
for paths and excludes raw record content.

Dialogue search excludes tool commands and outputs, reasoning and injected
context while retaining canonical text for viewing. Messages with empty search
projections remain canonical and produce no search document. Replacing a
projection with empty dialogue removes its old document.

Chat metadata is hydrated from PostgreSQL when results are built. Compatible
message vectors can survive title or excluded-context edits when their actual
embedding input is unchanged. Recipe changes use explicit service activation.

Claude Code and Codex JSONL records are limited to 8 MiB of UTF-8 payload per
line, excluding LF/CRLF. Oversized Codex completed `FileChange` and
`CommandExecution` lifecycle mirrors are validated as JSON and UTF-8 while
streaming, then omitted; their canonical tool records remain indexed as context.
These envelopes have a separate 64 MiB input limit, including line endings.
Malformed envelopes, oversized canonical messages, and unsupported oversized
event types fail indexing. Oversized input fails indexing with a source-specific
error; it is never truncated or marked
complete. A failed configured provider scan retains its previous messages and
checkpoints. These are record limits, not a total chat memory limit.
Codex SQLite history permits individual items up to 64 MiB because file-change
and tool-result items can exceed the JSONL limit. The 65,536-node structural JSON
limit still applies, and large normalized histories spill to disk. Tool bodies
remain canonical context rather than searchable dialogue.

## Embedding and reranking models

On Apple Silicon, indexing runs the FP32 embedding model through Core ML and
quantizes only the resulting vectors for storage. Batches select a 64-, 128-,
256-, or 512-token session using the model's tokenizer, retaining the 512-token
limit for long messages. Each shape compiles on first use and is cached on disk;
at most four sessions are retained during indexing. After upgrading an existing
Mac installation, rerun `mash models install` once to install the FP32 asset and
compile its Core ML cache.

On native Windows, indexing tries the FP32 ONNX model with Windows ML, then
DirectML. Other targets and Windows without a usable GPU use the quantized
ONNX CPU model unless a remote embedding worker is configured.

Contextual reranking uses the FP32 ONNX model. Windows prefers its managed
GPU worker when it is ready, with Windows ML and then DirectML. The CPU is the
fallback and the default elsewhere. Local CPU reranking runs in batches of at most four candidates of
similar length and can load while retrieval runs. Search never downloads
model assets.

An opt-in `[reranking]` remote worker (`deployment/reranking/`) scores a whole
pass in one bounded request using the same model revision and FastEmbed's
tokenization, so its raw logits are interchangeable with CPU logits. The client
validates the recipe (which pins the installed reranker revision), request ID,
document IDs and score bounds. If the installed revision differs, the token is
unset, the inputs exceed the worker limits, or the worker fails or misses
`timeout_milliseconds`, the entire pass reranks on CPU; engines are never mixed
within a pass and requests are never retried. The remote call is awaited on the
async runtime; CPU inference stays on a blocking worker.

Retrieval diagnostics report `reranker_engine` on the rerank stage: `cpu`,
`remote`, or `cpu-fallback` with `reranker_fallback` (`timeout`, `unavailable`,
`invalid-response`, `credential-missing`, `recipe-mismatch`, `input-limit`).

Warm-ups send an empty batch (no query or chat text). MCP and dashboard start
warm in the background unless `MASH_RERANK_WARMUP=off`. A non-watch `mash index`
warms only with `MASH_RERANK_WARMUP=on`, which the plugin's throttled
SessionStart catch-up sets; it waits up to 120 s for the warm-up after indexing
so its exit does not abandon a cold start. Fleet and manual indexing never warm
the worker.

Core ML cache construction is serialized across processes for each shape.
If an SDK compilation fails, mash tries one fresh cache directory and publishes
it only after successful model construction. Loaded sessions retain their old
cache until they finish; retired caches are cleaned up when no reader uses them.
Indexing reports model-loading progress while waiting or compiling.

## Memory and scratch storage

Service replay captures a canonical snapshot and materializes one chat at a
time with bounded inference and Qdrant mutation batches. Native clients stage
bounded source commands on disk. Metadata and model workspaces have separate
memory costs, so these batch limits do not establish a process memory ceiling.

Claude Code and Codex JSONL parsing uses a private, length-bounded file capture.
The parser keeps the original source path and message identities. Before accepting
it, mash verifies that the original file still contains the captured prefix,
using file identity and a content hash. Later appends can remain pending for the
next refresh; checkpoints describe the captured size and modification time.
Edits, truncations or replacement invalidate the old capture and require a fresh
read. Malformed captured records still reject that source; incomplete writes are
not silently dropped or certified. Other providers retain their stable-read
checks. Allow scratch disk space for concurrent input captures as well as
normalized staging: JSONL capture and verification add file I/O, without loading
the whole input into memory.

Normalized message payloads spill to private temporary files above a 16 MiB
inline budget. JSONL parsing, native Copilot CLI parsing and Claude reconciliation
feed this staging incrementally. Native delivery reads it in bounded batches.
Scratch files use `TMPDIR` and are removed when their owner finishes or fails.
Sensitive scratch SQLite stores use owner-only directories and files on Unix.
Checksums detect corrupt staging before publication. Metadata still grows with
message count, and some native adapters buffer their input before normalization.
See the [large-history staging measurement](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/benchmarks/2026-10-01-normalized-message-staging.md)
for the measured memory and disk-I/O tradeoff.

Claude native ancestry spills to private scratch SQLite above a 2 MiB inline
accounting budget; parent-chain cycle detection retains only two UUIDs. Exact
parent states and compaction replay behavior are preserved, and scratch failures
abort ingestion of that source. Compaction duplicate membership and saved original
parents share a separate store with the same 2 MiB inline accounting budget;
restoration streams one entry at a time, and each finished or interrupted replay
block releases its scratch store. These budgets are accounting thresholds, not
process RSS limits. Ordered dialogue UUIDs and their first native positions use
a third private store with a 2 MiB inline accounting budget. Missing UUID slots,
duplicate first positions and forward ancestry references remain exact.
Reconciliation lineage, spool offsets, model workspaces and other adapters still
have separate memory costs.
The [ancestry staging measurement](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/benchmarks/2026-10-02-claude-ancestry-staging.md)
records the whole-index memory reduction and indexing-time tradeoff.
The [replay staging diagnostic](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/benchmarks/2026-10-03-claude-replay-staging.md)
separately compares large compaction metadata with its previous in-memory rules.
The [dialogue identity diagnostic](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/benchmarks/2026-10-03-claude-dialogue-identities.md)
records its separate memory reduction and additional scratch-I/O cost.

## Provider history and identity

Setup detects these common roots when present. Indexing uses the configured service and selected providers.

- Claude Code: `~/.claude/projects`, `~/.config/claude/projects`
- Codex: `~/.codex/sessions`, `~/.local/share/codex/sessions`, and each directory's sibling `thread_history_1.sqlite`

Claude subagent transcripts share their parent's native session ID. mash uses
the session and native `agentId` together to index each subagent as an independent
chat, so it cannot replace the parent's history. Search never indexes history implicitly.

### Subagent markers

A chat is a subagent only when the agent's own marker says so; titles such as
"Work ONLY in …", file names and prompts are never evidence. The marker is kept
with canonical chat metadata and is recovered by reading the native history.
Ingestion carries it to the service, and catalogs and search expose the same
machine-qualified marker.

- Claude Code: every record naming an `agentId` has `isSidechain: true`, with
  one agent per transcript. The parent is the session's own chat (its
  `sessionId`), or, when the sibling `agent-<id>.meta.json` names a
  `parentAgentId`, that subagent's chat. The meta file gives the label
  (`description`), role (`agentType`), `spawnDepth`, `finished` (absent means
  unknown, not running) and `toolUseId`, the parent's exact spawning call. A
  record with `agentId` but no sidechain mark makes no subagent. Discovery adds
  the meta file as an optional dependency of `agent-*.jsonl`, so a change to it
  rereads the transcript; prefix capture still applies to the transcript.
- Codex: the rollout's first `session_meta.payload.source` (or `threads.source`
  in the paginated store) is `{"subagent": …}`. `thread_spawn` names
  `parent_thread_id`, `depth`, `agent_nickname` (label) and `agent_role`;
  any other shape (`"review"`, `{"other": "guardian"}`, an unknown kind) is a
  subagent without a parent. A subagent rollout copies its parent's
  `session_meta` after its own; only the first counts. `forked_from_id` with a
  non-subagent source is a fork the person started and stays an ordinary chat.
  The parent's `SubAgentActivity` events are not linked to a
  spawning call yet.
- Cursor: `subagentInfo` names the parent agent; its chat identity is taken in
  the same workspace folder. `toolCallId` is the spawning call.

Lists fold a subagent into its parent only when that exact parent (same agent,
machine and identity) is in the catalogue; otherwise it stays a row labelled
"subagent of a chat not on this machine". Parents carry `subagents`, the count
of indexed children; search hits and catalogue rows carry `subagent` with the
parent's title when it is indexed. Memory evidence keeps pointing at the
subagent chat that holds it.

### Sessions copied over SSH

The Claude desktop app keeps a local copy of each session it runs over SSH in
`projects/ssh-<sessionId>/`: `<sessionId>.jsonl` and its subagents'
`agent-<agentId>.jsonl` with their meta files, side by side. A Claude Code chat
is marked as an SSH copy only when the
transcript's parent folder is named `ssh-` followed by its own session ID; the
working folder (often the remote `/home/...` path) is never evidence. The copy
keeps the original's chat ID, so the dashboard drops a copy when a chat with the
same agent and ID from another machine that is not a copy is in the catalogue
or beside it in search results, and otherwise labels it "ran over SSH". The service retains the marker with canonical chat metadata.

Claude message UUIDs are scoped to their native session and agent, independent
of the transcript's physical path. PostgreSQL retains each physical source's
contribution and derives one logical chat from their union. Event-only workflow
journals do not create chats or require
a single agent identity. Agent consistency is enforced when the source contains
retained dialogue, including identity supplied by metadata records. Matching copies
are deduplicated; divergent branches retain their own causal context. Rewinding,
emptying, or deleting one copy removes only that copy's contribution. Conflicting
payloads or ancestry for the same native message UUID fail transactionally.
Repeated metadata events with conflicting parents are ignored when no retained
dialogue depends on them; ambiguous events in a message's parent chain still fail.
Compaction may append reduced copies of earlier dialogue with rewritten parents.
Mash retains the original archived ancestry only for an uninterrupted block of
existing UUIDs followed by a native compaction boundary whose logical parent and
preserved tail identify the preceding event outside that block. Replayed message
ancestry can also survive a new native `stop_hook_summary` directly linked to
the last duplicate, when that summary is confirmed by the next boundary. Another
new event or duplicate block discards the pending replay evidence. Replayed message
content must still match; unrelated reparenting and incomplete replay evidence
fail transactionally. The native compaction boundary remains a context root.
Native forks may retain the original session ID on their copied history. When
the new session's dialogue explicitly links into that history, the whole copied
transcript belongs to the fork's native session; the original remains a separate
chat. Nested forks follow the same rule. Unlinked transitions and interleaved
session IDs fail rather than silently combining unrelated histories. Records
without a UUID retain path-based fallback identity.

Native ingestion uses this reconciliation. Changing old path-based message IDs can require
re-embedding Claude messages; unrelated providers' vectors remain intact.
Source contributions increase PostgreSQL storage, especially with many physical copies.

## Tracing and diagnostics

For pipeline diagnostics, set `MASH_TRACE=1`. mash writes JSON trace events to
stderr, including process/request IDs, request elapsed milliseconds, nested stage spans, span busy/idle timing,
safe error kinds, and HTTP status codes. CLI JSON and MCP messages remain on
stdout. Only mash's own trace targets are enabled; dependency logs are excluded.
Trace fields omit query/history text, paths, filters, credentials, and vectors.
Existing indexing progress events can also appear on stderr.

Index traces separate discovery and checkpoint filtering, parser admission waits,
parsing retries, queue sends, application, embedding planning and wave reads,
CPU/Core ML inference batches, vector writes, and commits. Admission events
include the estimated reservation, budget, elapsed wait, and whether capacity
forced a wait. Inference events report batch counts and Core ML sequence shape;
they never include the texts or vectors. Request context follows parser and CPU
inference threads through the same propagation helper.

For example, `MASH_TRACE=1 mash search cbioportal --local 2>trace.jsonl`
exposes model loading, embedding, lexical retrieval, vector loading/scoring and
reranking. Use `MASH_TRACE=1 mash mcp` for repeated requests or
`MASH_TRACE=1 mash-server --server-config server.toml` on the shared server.
Spans describe inclusive lifetimes, not CPU time; nested and concurrent timings
must not be added together. Request IDs are
local to a process, paired with process IDs. With tracing enabled, shared
search and ordinary HTTP calls as well as Insights SQL and builder queries
send an opaque `x-mash-trace-id`. The `shared_http_request` client
span and the server's `http_request` span record the same `trace_id`. Enable
tracing on both processes and match that field to correlate status and timing.
The server replaces missing, malformed or duplicate IDs with a fresh local ID;
client tracing disabled sends no correlation header.

For analytical queries, the server's `analytics_phase` spans report `phase`,
`elapsed_ms`, `outcome`, and a typed `error_kind` when available. Start with
`queue`, `session`, `prepare`, `provenance`, `coverage`, `warnings`, `result`,
and `cleanup`. The `session` span includes `reader_acquire` and `authorize`.
`result` measures the result fetch and bounded conversion of rows, and the
builder adds a `builder_compile` span. An enclosing request can time out while
its active child phase closes as cancelled. PostgreSQL statement statistics and
diagnostic plan logs are a separate, owner-only source of evidence. See [the
troubleshooting guide](../troubleshooting.md#the-service-is-slow).

For async task and resource inspection, build with `--features console` and
`RUSTFLAGS='--cfg tokio_unstable'`, then run that binary with `MASH_CONSOLE=1`.
Connect `tokio-console http://127.0.0.1:6669` to its loopback telemetry listener.
This is independent of `MASH_TRACE`; ordinary builds omit console instrumentation.
See the [performance profiling skill](../../.agents/skills/mash-performance-profiling/SKILL.md)
for isolated builds, remote access and measurement limitations.

Successful shared response bodies are decoded into typed models on blocking
workers so large JSON responses do not occupy an async runtime worker. The
`shared_http_decode` child span records byte count, `mode` and success/error, with the
same request ancestry and no response contents. HTTP request timing includes
admission, network I/O, blocking-worker queueing and decoding. In `buffered` mode
the child measures parsing; in `streamed` mode it also includes waiting for body
frames. Streamed byte counts include reader read-ahead. The request span records `queue_ms`, the fixed `endpoint` name and
`admission` class. Each process admits up to eight interactive requests and one
bulk state/publication request. They use separate capacity, acquired before
sending HTTP. The 5-second search, 2-second metadata/context or 30-minute bulk deadline
includes queueing and waiting for decoding. A canceled decoder retains its
capacity until the blocking work finishes; cancellation does not interrupt
already-running JSON parsing. This bounds concurrent response work, not response
bytes or the number of pending callers. Node state streams immediately; other
responses use the fast buffered parser up to a 1 MiB preview, then stream through
a 64 KiB reader. This removes whole-wire retention for large responses without
truncating histories. Canceling a streamed request wakes blocked body I/O; it
does not preempt CPU parsing. Owned typed results and upstream frame buffers still
consume memory. Large-history paging and owned-data budgets
remain tracked in `mash-c0d.21.4`.
See the [response decoding checks](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/benchmarks/2026-10-03-shared-response-decoding.md)
for concurrency and relevance verification.
The [response admission checks](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/benchmarks/2026-10-03-shared-response-admission.md)
cover queue expiry, cancellation, separate capacity and remaining memory limits.
The [streaming control](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/benchmarks/2026-10-03-shared-response-streaming.md)
documents the large-state memory/parsing tradeoff and body cancellation checks.

## Additional provider formats

OpenCode is opt-in through `[providers.opencode]`, with `roots` pointing to
`opencode.db` (normally `~/.local/share/opencode/opencode.db`) or its containing
directory. It reads sessions and project metadata from native SQLite snapshots,
including WAL changes. Each session becomes one chat. Sessions with
`session_message` records use that history; other sessions use the native
`message`/`part` tables. User and assistant text is searchable; reasoning, tools,
files, shell output, compaction and synthetic/ignored text remain context only.
Reasoning is stored as `[Thinking]` messages and each tool part as a tool call
followed, once it settles, by its result with the error flag; text between them
stays the reply, whose first passage keeps the message ID. Synthetic messages
and synthetic text inside a legacy prompt are stored as system context.
Operational events and unknown part types are omitted. Session activity controls
the history horizon. OpenCode JSON records are checked for the 8 MiB byte limit
and a 65,536-node structural limit before typed decoding. OpenCode sessions have
a 64 MiB cumulative text-read budget and a 65,536-record limit; normalized
messages and individual legacy-message assembly have a 64 MiB retention budget.
Session metadata is capped at 8 MiB before fetching it. Exceeding these limits
fails indexing and preserves the previously indexed snapshot and checkpoint.
These parser budgets do not measure process RSS across concurrent workers.
The adapter follows the upstream
[database schema](https://github.com/anomalyco/opencode/blob/dev/packages/core/src/session/sql.ts)
and [message schema](https://github.com/anomalyco/opencode/blob/dev/packages/schema/src/session-message.ts).

GitHub Copilot CLI is opt-in through `[providers.copilot]`, with
`roots = ["/absolute/path/to/.copilot/session-state"]` or explicit `.jsonl`
event files. CLI directory discovery accepts native `events.jsonl` logs.
The adapter reads the v1 event schema: displayed human requests and complete
main-agent answers are searchable. Streaming deltas are omitted; augmented
model prompts and binary attachments are not indexed. Tools, reasoning,
injected prompts, autopilot continuations and subagent messages remain context
only. Each agent has a separate context chain, so interleaved subagents cannot
become neighbours of a main-agent search match. Clearing model context starts
a new chain while preserving earlier history; native file rewinds remove the
discarded messages on the next index run. Session IDs namespace message IDs,
including when a session is forked. The first settled logged workspace supplies
project and repository metadata; repository identifiers are kept as logged.
Missing headers, unsupported versions and incomplete records fail explicitly,
preserving the previous indexed snapshot until a complete refresh succeeds.
The native format follows the official [Copilot event schema](https://github.com/github/copilot-sdk/blob/main/nodejs/src/generated/session-events.ts)
and [VS Code history reader](https://github.com/microsoft/vscode-copilot-chat/blob/main/src/extension/chatSessions/copilotcli/common/copilotCLITools.ts).

Regular **Copilot Chat in VS Code** uses a separate adapter under the same
`[providers.copilot]` setting. Add VS Code's `User/workspaceStorage` and
`User/globalStorage` directories, or explicit `state.vscdb` files, alongside
the CLI root. On macOS these are under
`~/Library/Application Support/Code/User`; on Linux usually `~/.config/Code/User`;
on Windows `%APPDATA%/Code/User`. Insiders and custom user-data directories can
be configured the same way. Both formats can be indexed together:

```toml
[providers.copilot]
roots = [
  "/absolute/path/to/.copilot/session-state",
  "/absolute/path/to/Code/User/workspaceStorage",
  "/absolute/path/to/Code/User/globalStorage",
]
```

The read-only VS Code catalog selects local sessions, including empty-window
chats. Orphaned files and external CLI/cloud session entries are excluded.
Native JSON snapshots (including older plain-string responses) and JSONL
mutation logs are supported; logs take
precedence over retained snapshots. Edits, response updates and array rewinds
retain stable identities and remove discarded history on refresh. A partial
or invalid log preserves the previous indexed snapshot for retry. Draft input
is excluded. Human requests and answer markdown are searchable; hidden requests,
reasoning, tools and explicitly identified third-party participants remain
context only. Reasoning is stored as `[Thinking]` messages and each tool
invocation as a tool call (with its result when one is recorded), between the
passages of reply text they separate; the first passage keeps the reply's
message ID. A file named inside a sentence appears there by name, and files
attached to a request are listed in that request's content, never in its
searchable text. Prompts VS Code wrote itself are stored as system context.
Workspace and logged repository metadata support normal filters.
CLI and Chat session/message IDs have distinct namespaces. Both use the existing
`copilot` provider filter and provider settings. Their upstream schemas are
the [VS Code session store](https://github.com/microsoft/vscode/blob/f5f73df304d9c5eeab64d4d07eed57e007742a92/src/vs/workbench/contrib/chat/common/model/chatSessionStore.ts)
and [typed mutation schema](https://github.com/microsoft/vscode/blob/f5f73df304d9c5eeab64d4d07eed57e007742a92/src/vs/workbench/contrib/chat/common/model/chatSessionOperationLog.ts).

Cursor Agent is opt-in through `[providers.cursor]`. Configure its native `chats`
directory or an explicit `store.db`. Its config root is `CURSOR_CONFIG_DIR`, then
`$XDG_CONFIG_HOME/cursor`, then `~/.cursor`; chat databases are below
`chats/<workspace-hash>/<session>/store.db`. The reader takes read-only WAL-aware
snapshots and follows the latest root's reachable archives and current messages.
Repeated requests retain distinct identities through archive moves and rewinds.
Each thinking block, tool call and tool result is its own entry, with the call's
name and identity typed; none of them, nor model summaries, simulated prompts or
subagent histories, enters search prose. Where a store records its turns, a
current user message needs matching turn evidence to count as typed; a store
without turns has no such evidence, so its prompts are read from their text.
A chat's identity includes its workspace folder, because the same agent ID can
exist under two. Native workspace URIs and tracked repositories supply
project/repository filters, with the working directory in the injected context
as the fallback project. These stores keep no message times: a chat's last
update is then its store's last write.

Each blob is limited to 8 MiB, each protobuf to 65,536 fields, cumulative reads
to 64 MiB and retained normalized history to 32 MiB. Missing, corrupt or oversized
reachable history fails indexing and preserves the previous revision. These are
parser limits rather than process RSS limits. Cursor IDE is also supported through
explicit `state.vscdb` files or directories containing them. It reads the native
application KV schema and composer roots saved as versions 6, 9, 10, 11 and 18,
follows saved bubble order (inline, or in the numbered `composerConvHeaders`
chunk records of a root that keeps a header log), and
keeps native bubble IDs stable through edits and rewinds. A bubble's thinking
and tool call are entries of their own beside its text. Drafts, summaries,
orphaned bubbles, simulated/agent-sent prompts and operational rows do not enter
search prose. Any other root version rejects that chat alone, and a composer
that holds no conversation is not a chat. A root that names no workspace takes
the folder of the one workspace whose own state lists it. Each JSON record
is limited to 8 MiB and 65,536 nodes; each chat has a 64 MiB read budget
and 32 MiB retained-history budget. IDE and Agent identities remain distinct.
Its [native storage contract](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/docs/cursor-ide-ingestion-contract.md) records the
fixture provenance and remaining captured-session validation gates.
The [Cursor ingestion contract](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/docs/cursor-ingestion-contract.md)
records first-party fixture provenance and remaining real-session validation gates.

Grok Build is opt-in through `[providers.grok]`; `init` detects
`~/.grok/agent-host/sessions`. Configure that directory, the `agent-host`
directory above it, or an explicit `session.sqlite`. The agent host keeps one
store per session, `sessions/<session>/session.sqlite`, with the Cursor IDE's
two tables; the `agentHost:sessionManifest` record in `ItemTable` is what
distinguishes it and supplies the session ID, creation time and latest root.
Blobs are content-addressed in `cursorDiskKV` under `agentKv:blob:<sha256>`
and every one read is checked against its digest. The root and its messages
use the Cursor Agent encodings and limits above, and messages are read in root
order. The root's turn field is not interpreted, because its meaning in this
store is unverified: prompts are read from their text, and only summaries the
provider marks stay out of search prose. The title, last update and a fallback
project folder come from the `meta.json` beside the store, which is optional
and tracked as part of the source; without it the title is the first request
and the last update is the store's last write. `~/.grok/sessions` holds
prompts only and is not read. Chats carry the `grok` provider and identities
of their own, distinct from Cursor's.

Antigravity is opt-in through `[providers.antigravity]`; `init` detects
`~/.gemini/antigravity/conversations` (the Antigravity 2.31 app) and
`~/.gemini/antigravity-ide/conversations` (IDE 2.5.5). Configure those folders
or explicit `<cascade-id>.db` files. Mash reads native databases with
`user_version` 0 (IDE) and 1 (app); conversations started in the app's agent
manager are dialogue like IDE cascades. The encrypted `.pb` conversation files
beside them are not read. Mash opens a read-only SQLite snapshot, including
committed WAL changes; a closed WAL database without a `-wal` file is read
immutably and its stamp verified afterwards. No editor or language server is
required. A database with another version, or one SQLite cannot open, rejects
only that source: it is reported with the `unsupported-format` diagnostic
category, keeps its previous contribution, and leaves the pass incomplete
while other sources index. Repeated prompts have distinct native
step IDs, and surviving IDs remain stable after a history suffix is removed.
Displayed user prose and assistant responses enter search. Thinking, attached
text-block bodies, system steps, subagent context and copied fork history do not.
Supported reasoning and text-block attachments remain available in canonical
message views. Other attachment types, tool-step bodies and subtrajectories are
not currently reconstructed.

Each native BLOB is limited to 8 MiB, each chat to 64 MiB of reads,
65,536 steps/decoded fields and 32 MiB of retained normalized history. Unknown
step formats, SQL/protobuf disagreements, malformed timestamps and oversized
input fail explicitly and preserve the previous index revision. Native workspace
and Git-root URIs, or the app's workspace URI list, supply project/repository
filters when unambiguous; app conversations outside a project have none. The
[Antigravity contract](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/docs/antigravity-ingestion-contract.md) records native
writer/fork evidence and remaining real UI, successful rewind, CLI/Hub and
cross-version validation gates. These limits do not establish aggregate RSS.

For tree histories, `view --context N` includes up to N actual ancestors and
up to N messages along the first saved continuation from the match. It never
adds sibling replies because their file ordinals happen to be nearby. Contextual
reranking follows the same rule for local and shared search. Linear histories
keep their existing ordinal neighbourhoods. Cross-release schema changes use
history export/import and a search-views rebuild. Update the service before
publishing Copilot, Cursor or Antigravity histories from upgraded nodes.

Codex paginated history is read from an explicitly configured
`thread_history_1.sqlite`, with its sibling `state_5.sqlite` as a required metadata
dependency. Both databases are opened read-only and changes in either WAL invalidate
the snapshot. Built-in discovery includes these stores; explicit provider roots
must include them separately from `sessions`. Installation diagnostics warn when
a store exists beside a configured sessions directory but is not covered.
Thread IDs are preserved. For a paginated thread with stored items, the SQLite
source replaces only the JSONL mirror named by Codex metadata. Other JSONL sources
remain readable. Dialogue is searchable; reasoning, hooks and tool context remain
canonical context. Realtime transcript segments share the recorded rollout order;
promotion markers reference existing items without duplicating their content.
Unsupported item types reject the source
instead of silently replacing retained history with a partial transcript.
This reads locally available history; it does not fetch cloud-only pages or recover
records that Codex has removed. Keep exports when migrating old indexes.

Codex JSONL histories include raw response records and completed `UserMessage` /
`AgentMessage` turn items. Nearby raw/completed counterparts are paired once;
unmatched dialogue and separate repeated requests are retained. Started items,
streaming deltas and legacy event mirrors are omitted. See the
[native Codex contract](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/docs/codex-ingestion-contract.md) for migration fixtures
and reconciliation limits. Search does not migrate or ingest. Refresh compatible indexes explicitly with
`mash index`; see [upgrades](../upgrades.md) for cross-release changes.

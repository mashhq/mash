# Synchronization reference

[Documentation](../README.md) · [Project home](../../README.md)

The history plugin's SessionStart hook starts a detached, low-priority
incremental `mash index` at most every ten minutes and never waits for it, so
new sessions find a recent index; `MASH_AUTO_INDEX=off` disables it. A pass that
finds client ingestion busy (another index or a watcher) exits without changes.

Run `mash index --watch` for opt-in synchronization while the process remains
running. It indexes once at startup, then waits for one second of quiet after
history changes before refreshing. Set `--debounce-ms 500` to change that delay
(50–60000 ms). Continuous writes trigger a pass within ten seconds, or the
configured delay if longer. Passes run sequentially; changes during indexing
queue another pass. After each pass the watcher rests before changes can start
the next one: four times as long as the pass took, at least 30 seconds and at
most five minutes. Agent histories change for as long as an agent is working,
so without the rest a busy machine would index without pause. Existing provider and age settings still apply. `--full` cannot be combined with `--watch`.

A memory save citing its own session by `session_id`, refused because the
session's message is not in history yet, indexes that session itself when no
other process owns the upload queue: a pass over only the files holding it
(`discovery::session_paths`: a transcript named after the session, or the
store that keeps it with that agent's other sessions, of which the pass reads
only the cited sessions, `discovery::Reach::Sessions`), with scans that are not
authoritative, so they remove nothing they did not read, and that tell the
service they read only named sessions (`StartScan.selection`), so they never
decide whether the agent's history is complete. It reads every
history when no file names the session. The pass is a task of its own: the
save waits for it at most 40 seconds from the first refusal, reporting
progress every 3, then answers a retryable `index_busy` error saying the
session is still being indexed, while the pass goes on in that process and
leaves the queue as a finished pass does. A save asked again meanwhile finds
the queue owned and waits for that pass as for any other owner. Should the
process end first, the queue keeps what it had sealed, as after any
interruption.

When another process owns the upload queue, the save asks a leading watcher
for a pass at once: it writes the empty file `ingestion.pass-request` beside
the configuration and keeps resending its change every 3 seconds, within the
same 40 seconds. That save never writes the upload queue. The
watcher sees the file through its watch on the configuration's directory and
starts an ordinary incremental pass without waiting out its rest, deleting the
file just before the pass reads histories, so a request written before that is
served by the pass and one written later waits for the next. Requests coalesce:
any number of them come to one more pass, which starts 2 seconds after the
last pass ended, or, when a request started that pass too, no sooner than its
length, so requests keep the watcher indexing at most half the time. A request is
written only while a watcher leads, so nothing is left for a hook-started
`mash index`.

The upload queue is one SQLite database, `ingestion/queue.sqlite3` beside
the configuration. Only the process holding `ingestion/writer.lock` writes
it: one ingestion client at a time, the leading watcher during its passes.
Each sealed job and each acknowledgement is one transaction, synced before
it returns (`synchronous=FULL`, with `F_FULLFSYNC` on macOS): the service
binds a command's bytes to its sequence number, so an enqueue lost after it
was sent would leave the queue unable to send. `mash status` reads it
read-only. The parse caches and inbox reports stay files in the same
folder. Releases before the database kept the queue as `state.json`, job
folders and base files; the first open by a newer release imports them in
one transaction and removes them after it commits, or refuses and leaves
them unchanged when they cannot be sent.

One watcher leads for each configured client state. It holds an OS advisory
lock while watching. Other watchers remain in standby and retry leadership.
The OS releases the lock on exit or crash. A new leader starts an initial
scan so changes made while no watcher ran are reconciled.

Role changes appear as `watch-role` events on stderr. Explicit one-shot
indexing also uses delivery-queue writer admission.

The watcher uses native `notify` filesystem events, ignores file reads and
unrelated files, and notices JSONL creation, modification, replacement, and
deletion. It reloads configuration on each pass and watches for config/model
marker changes. Missing roots are watched through their nearest existing parent.
Removing an authoritative configured root reports an error rather than purging
its history; removing individual sources from an existing root is reconciled.
Failed indexing and pending delivery retry after 30 seconds without
requiring another file change. A reconciliation pass every five minutes recovers
missed events. Model installation remains explicit.

Embedding and view materialization belong to the service. Client watchers
scan native sources and deliver bounded commands. Their pending queue and
acknowledged checkpoints survive process restart.

Each source read captures a fresh stamp and retries detected changes up to three
times, with 50 ms between attempts. Native ingestion uses this stable-read check. Stable malformed input fails without retries. If a source keeps
changing, indexing returns a retryable `source-changed` error recommending `index`;
an incomplete scan cannot authorize removal of missing histories. Captured source
results are checked again before they are sealed for delivery. If the source changed while waiting,
the stale content is discarded and a new bounded stable read runs before any
content or checkpoint is replaced. A removed source still requires another
indexing pass.

Watch mode writes one JSON result per completed pass to stdout (newline-delimited
JSON); progress and typed errors go to stderr. Ctrl-C finishes the active pass
and exits. MCP does not watch history and rejects `--watch`, `--debounce-ms`, and
the retired `watch_start`, `watch_stop`, and `watch_status` tools. Run the CLI
watcher separately; MCP sessions read the service's committed updates without reconnecting. Without a watcher, refreshes come from explicit CLI/MCP indexing or the
plugin's throttled session-start indexing pass. No daemon is installed.

Searches that include this computer report `freshness_warnings` in JSON, MCP
text, and the dashboard when local provider scan evidence is incomplete,
unverified, or unreadable. Searches still return results from the retained
index. Search no longer inspects watcher activity. Check `mash status` or
`mash doctor` for a configured watcher service, and the watcher's output for
failures. A completed scan describes the last pass. This check does not crawl
source history or detect newly created files. Empty first pages for local
search include a refresh hint in `notice`.
To suppress these warnings (enabled by default, no rebuild required):

```toml
[views.query]
freshness_warnings = false
```

This switch does not suppress schema incompatibility errors. MCP returns those
as errors in both text and structured output, with reconnect/upgrade guidance
for incompatible service schemas.

Long-lived MCP and watcher processes register private runtime records beside
their selected configuration. Diagnostics expose their PIDs, running revisions,
invocation paths and whether the executable still matches. Older unregistered
processes may be absent. A fresh MCP probe checks its own short-lived child
process and removes that registration when it exits.

After executable replacement, MCP rejects new mutations when they acquire the
session's mutation guard; CLI watchers check before each pass and once per second
while idle or standing by. Already admitted operations may finish. Reconnect MCP
or restart the CLI watcher after upgrading. This is an admission check, not
transaction fencing against an installer racing a check. Read-only MCP tools
remain available, but use the running release's schema and contract.

Run `mash status`, or call the MCP `status` tool,
to inspect `shared_index.activity`: service-wide occupied/capacity counts and
live operations belonging to your authenticated group. Each operation reports
its node, kind, phase, elapsed time, phase counters, and time since its last
reported progress. Counters reset at phase boundaries and do not certify durable
commits. Long database statements can run without intermediate updates; elapsed
time alone does not prove a stall. Detached server work remains visible after
its requester disconnects. Completed work disappears; server restart resets the
inventory. Older servers omit this field, which means unknown.
The `checking_search` phase checks collection health once and probes retrieval
after awaited document writes. Normal background optimization does not delay
publication: no collection-wide optimizer drain is required. Failed or paused
optimization and failed probes still return errors. Certification describes
applied search data, not an idle optimizer or a guarantee of query latency under
load.

When mutation slots are occupied, up to 32 authenticated requests wait in FIFO
order for at most five minutes before returning a retryable capacity error. Waiting
is reported as `waiting_for_capacity`, separately from receiving an upload or
waiting for the node's writer lock. The handler does not collect upload bodies
until admitted. Queue overflow is rejected immediately. Dropping a waiting
handler releases its queue position; disconnected sockets may remain waiting
until the server observes cancellation or the deadline expires. Once work is
admitted and detached, it retains its slot through completion. This bounds
waiting and active work independently; it does not increase publication capacity.

With `MASH_TRACE=1`, service-operation start, phase transitions and end events go
to structured server logs, correlated by operation ID. Events include node IDs,
timings and enum phases, never history contents or credentials. Mutation outcome
events distinguish success from failure. Status is a point-in-time observation;
it does not queue work, increase concurrency or retry mutations.

Use that same status response
to inspect `shared_index.nodes` for every publishing node in the configured
group. Each node includes its revision, chat/message counts, and UTC
timestamps:

- `last_synced_at`: last successfully committed indexing/publication check,
  including a check with no new data.
- `last_updated_at`: last committed data update or deletion. A check with no
  changed data preserves this timestamp.

The API records these timestamps in the machine's canonical head inside its PostgreSQL transaction.
Failed uploads leave them unchanged. They describe received
index data, not the newest source message's timestamp or proof that a node is
currently online. Older nodes can have null timestamps until they publish with
this version. Use `mash status` to inspect service freshness. The check is read-only.

`shared_index.unpublished_nodes` lists configured members of the authenticated
group that have no retained publication, in sorted order. An empty array means
every member configured on this API has published; an omitted field means that
membership scope was not supplied. Published nodes still require separate
lexical/dense readiness and provider-coverage checks. This reflects the API's
current credential configuration, not network discovery, liveness or proof of
complete source coverage; historical publications remain in `nodes` even if
their credentials are later removed.

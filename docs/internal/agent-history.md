# Agent history architecture

Mash searches chats with coding agents across providers and machines.
Its domain is chats, messages, turns, tool activity, and attachments. The
supported provider adapters interpret each agent's retained history without
writing to the agent's files or databases.

## Canonical history

A chat has a provider, stable identity, title, project, repository, and activity
times. A message belongs to a chat and has a stable identity, dialogue role,
canonical content, interpreted searchable text, tool activity, and attachments.
A Claude Code chat's title is the latest name on its `custom-title` records,
falling back to the first visible user message; the title's recorded origin is
`unknown` for a name, because per-source origins are not stored.
Display order is separate from identity. Explicit branch ancestry refers to
message IDs, so inserting earlier history does not redirect existing branches.

Turns group related dialogue within a chat. They are derived from canonical
messages after writes; they are not an independently published or archived data
source. Provider-specific evidence, including Claude's retained branch
contributions, remains explicit where needed to reconstruct the history.

Message `metadata` retains typed model attribution and tool execution evidence.
`model.observed` identifies the model reported on an assistant response.
`model.requested` records the model selected for its request. The selected
model can differ from the responding model.
Unknown identities and Claude's synthetic responses retain null attribution.
Codex paginated history currently has no response model identity in its item
records. Provider availability depends on the fields retained by that version
of the agent.

| History source | Observed model | Requested model | Measured tool time |
| --- | --- | --- | --- |
| Claude Code | Assistant response model | Unknown | Unknown |
| Codex rollout | Unknown | `turn_context.model` | Unknown |
| Codex paginated history | Unknown | Unknown | Item duration or execution boundaries |
| OpenCode | Assistant response model | Unknown | Tool execution boundaries |
| Copilot CLI | Assistant response model | Unknown | Paired execution lifecycle events |
| Copilot IDE | `result.metadata.resolvedModel` | Request `modelId` | Terminal and subagent recorded duration |
| Cursor Agent | Unknown | Unknown | Native tool call execution boundaries |
| Cursor IDE | Unknown | Human bubble `modelInfo.modelName` | Tool bubble execution boundaries |
| Antigravity | Step model identity | Step requested model or alias | Tool step execution boundaries |

Cursor IDE carries the human bubble's selection into the following assistant
messages until the next human bubble. Cursor Agent joins native execution
boundaries to current tool records by call ID. Duplicate native IDs leave
timing unknown. Archived records retain their own available evidence.
Antigravity uses recorded model names where available, with positive native
enum values retained as `antigravity:model:N` or `antigravity:alias:N`.
Display labels never supply model identity.

These mappings cover Cursor Agent's September 28, 2026 native descriptors,
Cursor IDE 3.22.12, Antigravity 2.5.5 protobuf descriptors, and VS Code's
persisted Copilot session schema at commit
`f5f73df304d9c5eeab64d4d07eed57e007742a92`. Older histories can omit the fields.
Copilot terminal duration is milliseconds measured by command detection.
Its terminal timestamp records completion, so it supplies no start boundary.
Subagent payloads explicitly record a start timestamp and duration in
milliseconds. Generic Copilot IDE tool invocations can retain unknown timing.

Tool calls and results retain optional `execution` fields. `duration_ms` has
`duration_source` equal to `provider` for a recorded duration, or
`execution_boundaries` for a nonnegative difference between recorded tool
execution boundaries. Codex item start/end columns, OpenCode tool times, and
Copilot CLI execution lifecycle events provide these boundaries. Copilot
pairing includes the agent lane and call ID. Repeated starts are ambiguous.
Missing, negative and reversed intervals have no calculated duration. Explicit
zero durations remain zero. Message timestamps alone never produce execution
durations. Provider status strings retain their original vocabulary.

Interpretation version 4 causes existing source checkpoints to request replay
through the ordinary indexing path. Retained metadata survives archive and
shared publication. Fields absent from canonical history remain unknown until
their provider source can be read again.

The canonical analytical reader exposes `messages.model_id` as observed and
`messages.requested_model_id` separately. Its `tool_calls` rows retain source,
chat and endpoint message identities. Pairing requires unique matches in both
directions and respects canonical branch ancestry. A selected date range may
leave a call or result unmatched. Duplicate or ambiguous matches have null
duration and explicit `pairing_status` and `duration_status` values.

When a scope excludes an intermediate ancestor, a bounded canonical query reads
its identity and parent header to establish the branch. Excluded bodies and tool
observations remain outside the snapshot. Dangling ancestry produces explicit
ambiguity, cycles fail the read, and chats with tree evidence never use linear
ordinal pairing for separate roots.

Analytical `started_at` and `completed_at` preserve epoch milliseconds.
`duration_message_id` identifies the observation supporting the duration.
`call_execution` and `result_execution` retain endpoint-owned measurements for
further scoping. The flat measurement prefers a result with duration, a call
with duration, a result observation, then a call observation. It takes one whole
observation and never combines unrelated timestamps. Names and native tool
kinds belong to the call. Further filtering of an already ambiguous snapshot
keeps that ambiguity because excluded ancestry cannot establish a unique pair.

Older Codex canonical tool envelopes retain `durationMs` and status in their
stored content. The reader recovers those fields with the typed item decoder,
including from imported archives, without opening provider files. Fields that
were discarded before reaching canonical storage still need provider replay.

Silver stores chats, messages, and turns in separate tables. Chat provenance
and message fingerprints live on their canonical rows; ingestion checkpoints and
publication bookkeeping remain separate. Message roles, positions, and content
are required. Deleting a derived turn clears its message references; deleting a
chat removes its messages and turns. A configurable hierarchy of arbitrary
content types is outside the product boundary.

## Search and synchronization

SQLite silver is canonical. Qdrant holds rebuildable lexical and vector search
views, using the same engine and collection schema locally and on the shared
server. Search results identify the provider, chat, message, and publishing
node needed to retrieve the original context.

Local indexing reads provider histories and commits silver before refreshing
views. Shared publication sends that local history over the authenticated
WebSocket protocol. Baseline backfill, incremental publication, retained
checkpoints, deletion intent, and acknowledgement guards preserve recoverability.
Views may be certified only against history already committed to silver.

Offline local replay and server replay rebuild views from silver. Embeddings may
be reused only when the actual prepared text, model, dimensions, and recipe
match. Search availability must not imply that an unfinished backfill is complete.

## Portable history and releases

Exports preserve sensitive canonical agent history and retained attachments,
without credentials, provider files, models, or retrieval indexes. Archive
envelope `format_version = 2` and history `record_schema_version = 5` are separate
contracts. Record schema 3 adds native recall history; schema 4 adds extraction
batch receipts. Schema 5 adds model attribution and explicit tool execution
metadata. Schema 2, 3 and 4 archives remain importable. Chat records describe
history; archived parent positions are resolved to stable message IDs within the
import transaction before commit.
Record ownership and links are remapped for copies and retained for
identity-preserving restores. Earlier record schemas are rejected.

The [migration policy](database-migrations.md) calls for shared local/server
SQLite migrations and independent preservation of valid Qdrant data. Schema-62
binaries do not implement migrations yet: incompatible local history still needs
compatible export/import, and retired shared history needs republishing and a
views rebuild. Shared synchronization requires protocol 5 and sync catalog schema
1; existing unversioned catalogs are rejected untouched.

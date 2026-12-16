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

A message's `origin` says who put it into the chat. Agents store their own text
as user-role records too. A user-role message gets the origin its provider
record attributes it to; every other role, and every record no field
explains, is `person`. Analytics counts `person` user messages with dialogue
as prompts and leaves the rest out of text selections. Identity, ancestry,
dialogue and search do not depend on it; schema 24 stores it.

| Origin | Claude Code evidence | Codex evidence |
| --- | --- | --- |
| `harness` | `isCompactSummary`; `isMeta`; `turnOrigin` `host_synthetic` or `system`; a message that is exactly `[Request interrupted by user]` or `[Request interrupted by user for tool use]` | Every `content_item_kinds` entry is `goal.`, `agents_md.`, `environments.`, `additional_content.` or `skills.` context |
| `notification` | `origin.kind` `task-notification`; `turnOrigin` `task_notification` | None |
| `agent` | `origin.kind` `peer` or `coordinator`; `turnOrigin` `peer`; remaining dialogue in a record marked `isSidechain` | Remaining user dialogue in a rollout whose own `session_meta` names a subagent source |
| `program` | `turnOrigin` `sdk` | None |
| `schedule` | `turnOrigin` `scheduled` | None |

Claude Code's record-level `origin.kind` decides before `isMeta` and
`turnOrigin`, so a prompt the person queued into a turn something else started
stays theirs, and `origin.kind` `human` is never reattributed in a subagent. A
Codex message with any `user.` part, or a part of a kind not listed, is the
person's outside a subagent. The subagent rule applies only to user messages
with dialogue that no other field classified. OpenCode records its synthetic
text as system messages; Copilot, Cursor and Antigravity record no such
evidence, so their messages are `person`. Interpretation version 5 introduced
origins: history stored earlier reads `person` until it is read again.

Claude Code queues a message the person types while it is working
(`queue-operation` records: `enqueue`, then `dequeue` or `remove`). One it
takes when the turn ends becomes an ordinary user record. One it delivers
inside the running turn, beside a tool result, is written only as an
`attachment` record of type `queued_command`, and its queue entry is removed
with reason `absorbed_mid_turn`. Mash reads that attachment's `prompt` as a
`person` message when the attachment's own `origin.kind` is `human` and it is
not `isMeta`, under the record's `uuid` and `parentUuid`, where it reached the
agent. Queue operations are not read: a message taken back or cleared before
delivery (`dequeue` for editing, `remove` without a reason or with
`cleared_on_cancel`) has no attachment, and a delivered one has exactly one, so
the attachment alone decides. Queued task notifications, other sessions'
messages (`peer`), a coordinator's, prompts with no origin, and every other
attachment type (files, hook output, reminders) stay out of dialogue and remain
links in ancestry. The agent's work after a mid-turn message answers it, so
the message opens a turn (`user_reply`), and messages delivered together open
one. Interpretation version 9 introduced these messages; earlier releases left
them out. Xenia's transcripts in December 2026 (Claude Code 2.1.24x–2.1.33x)
held 6,877 queued commands: 1,788 the person's, 4,556 task notifications, 292
from other sessions, 240 from coordinators and one with no origin.

A chat's start (`crates/mash-silver/src/start.rs`) says how it began, apart
from any message's origin: `interactive`, `headless` or `unknown`, with the
provider's own name kept as `started_via` (at most 64 printable ASCII
characters; anything else keeps the mode without the name). Schema 25 stores
it on `mash.chats` and `mash_analytics_v1.chats`; interpretation version 6
introduced it, and earlier chats read `unknown` until read again. Search
fingerprints leave it out, as they leave out the subagent marker.

| Provider | Field | Interactive | Headless | Unknown |
| --- | --- | --- | --- | --- |
| Codex rollout | first own `session_meta.payload.source` | `cli`, `vscode` | `exec`, `mcp`, a `{"subagent": ...}` object (`started_via` `subagent`) | another name; no source |
| Codex paginated history | `threads.source` column, same vocabulary | as above | as above | as above |
| Claude Code | first record's `entrypoint`, then the first non-injected user record | first prompt `origin.kind` `human` or `turnOrigin` `human`; otherwise entrypoint `cli`, `claude-desktop`, `claude-vscode` | first prompt `turnOrigin` `sdk`, `scheduled`, `peer` or `task_notification`; any `isSidechain` transcript | `sdk-*` or another entrypoint whose first prompt says neither; no entrypoint |

Claude Code's `sdk-cli` entrypoint is shared by scripts (`claude -p`, Agent SDK
programs) and by the desktop and phone chat apps, which drive the same front
end, so it alone never decides. Observed on Xenia in December 2026: Codex
sources `cli`, `vscode`, `exec` and subagent objects (originators
`codex-tui`, `Codex Desktop`, `codex_chatgpt_ios_remote`, `codex_exec`, `zed`);
Claude Code entrypoints `claude-desktop`, `sdk-cli` and `cli`. OpenCode,
Copilot, Cursor and Antigravity record no start and read `unknown`. A headless
start never changes message origin: a person can type `codex exec` too.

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
zero durations remain zero. Message timestamps never produce a recorded
`execution`. Provider status strings retain their original vocabulary.

Claude Code, rollout-file Codex and most other agents record no runtime, so a
tool row whose agent recorded no execution time is estimated from message
timestamps. Its `started_at` is the timestamp of the message that made the
call. When the row is paired, the call and result are different messages and
the result's timestamp is later, `duration_ms` is the difference,
`completed_at` is the result's timestamp, `duration_source` is
`message_boundaries`, `duration_status` is `derived` and `duration_message_id`
names the result message. A missing timestamp, a result at or before its call
and an ambiguous pairing leave the duration unknown. A recorded runtime is
never replaced, and a row with any recorded execution time keeps exactly those
times. `duration_status` is `measured` only for a runtime the agent recorded,
so measured counts and duration aggregates leave derived durations out.

A derived duration is an upper bound on the tool's runtime, never a
measurement. It includes whatever happened between the two messages: a
permission prompt, the wait for calls issued before it in the same response,
and the agent writing the record. Calls issued in one message share its start,
and results batched into one message share its end. OpenCode, Cursor and
Copilot Chat stamp a call and its result with one shared timestamp, so their
calls stay unknown unless the agent recorded a runtime.

The estimate is computed in two places that must agree: the write-time
derivation (`mash_silver::tool_activity`, stored in `mash.tool_activity`) and
the analytical reader (`history/analytics/tools.sql`), which recomputes it from
the call and result messages that are in the selection. The reader therefore
reports derived durations and starts for rows stored before schema 21 without
rewriting them, and reports a duration only while both messages are in the
selection. The stored columns of such a row change the next time its chat is
written or imported.

The reader does not read those messages. Each tool row stores its call
message's and its result message's timestamp and turn (`call_created_at`,
`call_turn_id`, `result_created_at`, `result_turn_id`), which is what decides
whether that endpoint is inside a time window or a turn selection. They are
written with the row, in the transaction that writes its chat, and an endpoint
is always a message of the row's own chat. Schema 22 added them and filled
every stored row once, in its migration. A message's timestamp or turn changes
only when its chat is rewritten, which rewrites the chat's tool rows too.
Before schema 22 the reader joined every tool row to the selected messages
twice to learn the same facts, which was most of the cost of a tool query over
a long history.

A tool row's `turn_id` is the turn of its calling message, or of that
message's nearest ancestor in a turn, since a message without dialogue is in
no turn itself. A message with no recorded parent follows the previous message
of its chat. This is stored at write time only, so rows written before schema
21 gain it when their chat is next written. A selection with a time window can
exclude that turn, so there a tool row has a turn only when a selected
endpoint message is itself a turn member.

### Interpretation versions

Each agent's sources are read under that agent's interpretation version
(`crates/mash-silver/src/certificate.rs`): the shared part
`SHARED_INTERPRETATION` plus the agent's own part in
`adapter_interpretation`. Source stamps, scans, the client's checkpoints,
delta bases and parse caches, and the service's source contributions carry
it. The service takes a source or scan only at its agent's current version,
and reports a machine's coverage unverified while any of its sources holds
another; `mash status` and `mash doctor` say how many remain, by agent. A
source whose checkpoint holds another version is read again by the next
`mash index`, whatever its age, the most recently changed first, and sent
whole. Fields absent from canonical history remain unknown until their source
is read again; retained metadata survives archive and shared publication.

When an adapter change reads one agent's history differently, raise that
agent's part only: its sources alone are read again. Raise the shared part
only for a change to how every agent's history is read, such as canonical
enrichment or the message model; it reads every source of every agent again.
Neither part may ever fall, which keeps every agent's version rising and
never repeating one it held. Versions became per agent at 9, the single
version every stored stamp then carried, with every agent's own part 0, so
that change read nothing again. Name the version in this guide where a field
it introduces is described, as the earlier ones below are.

Versions 1 to 9 were one number for every agent. Version 4 asked every
checkpoint to replay through the ordinary indexing path; 5, 6, 7 and 9 are
described where their fields are.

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
observation and never combines unrelated recorded timestamps. The two
endpoint fields hold only what the agent recorded, never an estimate. Names and native tool
kinds belong to the call, except on a row stored without one whose result names its
tool, as a Codex `functionCallOutput` does. Further filtering of an already ambiguous snapshot
keeps that ambiguity because excluded ancestry cannot establish a unique pair.

Older Codex canonical tool envelopes retain `durationMs` and status in their
stored content. The reader recovers those fields with the typed item decoder,
including from imported archives, without opening provider files. Fields that
were discarded before reaching canonical storage still need provider replay.

Codex paginated history records a tool's name only on items that call a named
tool: `mcpToolCall`, `dynamicToolCall` and `collabAgentToolCall` carry `tool`,
and `functionCallOutput` carries `name`. `commandExecution`, `fileChange`,
`webSearch` and `imageGeneration` carry none, so their item type is their tool
name, as Codex writes it; Mash never maps them to the model-facing names of a
Codex version (`exec`, `shell`, `apply_patch`). Rollout `function_call` and
`custom_tool_call` records carry `name`. Interpretation version 7 introduced
these names; the service also recovers them from stored envelopes whenever it
derives a chat's tool rows, which happens when the chat is written.

PostgreSQL stores chats, messages, and turns in separate tables. Chat provenance
and message fingerprints live on their canonical rows; ingestion checkpoints and
delivery receipts remain separate. Message roles, positions, and content
are required. Deleting a derived turn clears its message references; deleting a
chat removes its messages and turns. A configurable hierarchy of arbitrary
content types is outside the product boundary.

## Search and synchronization

PostgreSQL is canonical. The service owns rebuildable Qdrant lexical and
vector views. Search results identify the provider, chat, message and machine
needed to retrieve context.

Clients read native provider histories and enqueue bounded source commands.
PostgreSQL commits a command with its receipt before the service refreshes
search. Source contributions, scan coverage and tombstones remain durable
independently of Qdrant certification.

Service replay rebuilds views from retained canonical history. Embeddings may
be reused when the actual prepared text, model, dimensions and recipe match.
Source coverage and search readiness are separate facts.

## Portable history and releases

Service archives preserve sensitive canonical chats, messages, source
contributions, ancestry, tool activity, retained attachment bytes, coverage,
tombstones and memory. Credentials, provider files, models and retrieval
indexes have separate lifecycles.

The current archive contract uses bounded typed frames, a manifest, digest
and terminal counts. Format 3 carries optional chat delivery and message
source facts; exports without those facts remain format 2. Format 2 adds each chat's recorded
main checkout and, after memory, the group's `projects` and `project_aliases`
rows that name repository addresses or the archived machine's own folders
(written without a machine and restored as the destination's); import adds
them only where the group has no row of its own. Format 1 still imports. Import validates the complete archive
and remaps ownership to a fresh destination machine in one transaction.
Its operation receipt supports recovering a repeated request's outcome.

The exact format lives in `crates/mash-protocol/src/shared/protocol/archive.rs`
and `crates/mash-history/src/history/archive/format.rs`.
Legacy SQLite archive formats require a separately verified conversion.
The [migration policy](database-migrations.md) defines PostgreSQL startup
migrations and independent Qdrant preservation.

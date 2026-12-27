# Mash service API and operations reference

[Documentation](../README.md) · [Project home](../../README.md)

All clients reach one authenticated Axum service. It owns PostgreSQL canonical
history and Qdrant search for each configured group. Machine tokens authorize
group reads and machine-owned mutations. Database credentials remain on the
service host. Node HTTP clients disable redirects.

The maintained route table is `crates/mash-server/src/routes.rs`. Its typed
handlers generate the OpenAPI contract. The following groups describe the
surface without duplicating every request schema.

| Route group | Purpose |
| --- | --- |
| `/v1/ingestion` | Bounded native-history commands and durable receipts |
| `/v1/ingestion/batch` | Contiguous ingestion commands committed in one transaction |
| `/v1/chats`, `/v1/catalog`, `/v1/chat`, `/v1/view`, `/v1/contexts` | Canonical metadata and transcript reads |
| `/v1/search`, `/v1/search/typing`, `/v1/freshness` | Certified dialogue search and readiness |
| `/v1/query`, `/v1/analytics/*` | Typed queries, logical schema, bounded analytical SQL and datasets |
| `/v1/records/*`, `/v1/record` | Memory reads, extraction and owned mutations |
| `/v1/attachments`, `/v1/attachment` | Owned canonical attachment metadata and bytes |
| `/v1/forget` | Owned deletion with persistent tombstones |
| `/v1/archive`, `/v1/archive/import` | Portable canonical export and transactional import |
| `/v1/events`, `/v1/status`, `/v1/heartbeat` | Bounded change notifications and service state |
| `/v1/join/*`, `/v1/admin/*` | Machine enrollment and separately authorized administration |
| `/v1/assistant`, `/v1/assistant/ask`, `/v1/assistant/{dialect}/*` | Mashy questions and the model gateway, using the service's model key |

## Protocol versions

One integer, `PROTOCOL` in `crates/mash-model/src/service_protocol.rs`,
versions this API. Every request names the client's protocol and release in
`x-mash-protocol` and `x-mash-version`; every answer, refusals included, names
the service's protocol, the oldest client protocol it serves
(`x-mash-oldest-protocol`) and its release. A request without the header is
protocol 0, a Mash from before protocol versions.

- **The window.** A service at protocol N serves clients at N and N − 1
  (`WINDOW`). A client works with a service at its own protocol or newer, as
  long as that service still serves it. So the service upgrades first and its
  machines may follow a protocol behind. Database schema checks are separate:
  they guard the service's PostgreSQL and do not involve clients.
- **Outside the window.** The service refuses the request before any route
  reads it, with a `schema-incompatible` error. The client checks every
  answer's headers (`crates/mash-protocol/src/shared/client/window.rs`) and builds
  the guidance itself: both releases, both protocols, and whether to upgrade
  the service or this machine. Clients from before protocol versions show
  their own words for an incompatible schema. An answer without the headers,
  from such a service or a proxy, is not refused. `mash status` shows the
  service's release, protocol and whether this machine is inside its window;
  `mash doctor` names which side to upgrade.
- **The readiness probe.** `GET /v1/freshness` is served to any protocol,
  with or without the header, so health checks, supervisors and `curl` keep
  working across upgrades; its answer still names the service's window. It
  still requires a credential. Every other route is refused outside the
  window, so tests and scripts that call the service directly send
  `x-mash-protocol` as Mash's own client does.
- **Within the window the API only grows.** Add routes, optional request
  fields, and response fields that older clients ignore. Never rename, remove
  or retype anything, make a request field required, add a value to a response
  enum, or add a field to a response type that older clients read with
  `deny_unknown_fields`, because they refuse unknown fields. Many response
  types are strict: add the field to a lenient type, or raise `PROTOCOL` and
  leave the field out for older clients (handlers read the caller's protocol
  from `window::Client`; list the field in `SENT_ONLY_TO_NEWER_CLIENTS`).
  Raise `PROTOCOL` only for such a branch, when the service starts to rely
  on something older clients do not send, or when clients start to send
  something older services do not take: a client works only with services
  at its own protocol or newer.
- **History.** Protocol 1 added the window. Protocol 2 added the
  `ObserveSources` ingestion command and, before its release, the
  `/v1/records/queue` read, the `/v1/records/review` write, the `review`
  record change and a record body's optional `icon`, which is left out of
  answers to protocol 1 clients because they read the body strictly
  (`window::fit_records`), the project routes, an ingestion chat's optional
  `main_project`, the `list_chats` `project` filter, the search filter
  `in_project`, and the catalogue's `project_key` and `project_name`, left out
  for protocol 1 clients (`window::fit_chats`); services serving protocol 2 no longer
  serve Mash from before protocol versions (protocol 0). Protocol 3 adds
  `base.lineage` to ingestion source deltas. A protocol 2 service rejects
  that unknown field, so the service must upgrade before clients send it;
  protocol 3 services still accept protocol 2 clients' whole lineage.
  Protocol 4 adds the concrete `custom` provider and exporter selectors.
  Protocol 3 clients get native chats and search hits, filtered before paging;
  an analytical source containing custom agents instead requires an upgrade,
  because silently omitting those rows would claim incomplete history was
  complete (`window::custom`). Protocol 4 retains protocol 3's contract.
  Protocol 5 adds optional agent-chat delivery and message-source facts;
  protocol 4 clients receive answers without those fields. Archives carrying
  these facts use format 3 so older importers refuse them without losing data;
  archives without them remain format 2. Protocol 5 services also hold each
  source and scan to its own agent's interpretation version rather than one
  for all agents; every agent was at 9, the single version earlier clients
  send, so their uploads are taken as before. A machine's freshness adds the
  optional `reread.agents`, which earlier clients ignore. Protocol 5 also
  stopped calling canonical history "silver": freshness and coverage name a
  machine's `history_state` (was `silver_revision`) and `source_coverage`
  (was `source_silver`), a lexical or views manifest's `history` (was
  `silver`), and the activity phases `applying_history`,
  `finalizing_history` and `committing_history` (were `*_silver`). Clients
  before protocol 5, and the readiness probe called without a header, are
  answered with the earlier names (`window::Named`,
  `RENAMED_FOR_NEWER_CLIENTS`); drop that when protocol 4 leaves the window.
  The service's stored machine heads and views records keep their original
  keys, so existing history and search stay valid.
  Protocol 6 adds the Insights runtime's `document.question_periods` opt-in.
  New clients send it, so the service and its runtime upgrade first. The
  runtime leaves the default question period out of serialized definitions;
  older clients keep reading ordinary reports. An older client asking for an
  all-history report (including a list containing one) receives an upgrade
  error, rather than unsupported fields or a silently narrowed question.
  Its saves and duplicates are refused before changing an all-history
  definition, with the save check under the report lock. The server forwards
  numerical operation bodies unchanged; it handles `chart` in Rust. A configured
  local runtime executable must be upgraded with its client too.
  Protocol 7 adds the Insights runtime's `saved_questions` operation for
  reusable wording. The service and runtime must upgrade before clients send
  it. Retired `question_methods` and `question_patterns` requests return
  upgrade guidance without writing files or executing plans. Existing saved
  questions retain their IDs and all phrasings; report questions retain their
  filters and period. Legacy plan fields are discarded on read and omitted
  from subsequent explicit saves. Loading an old file never rewrites it.
  Protocol 8 adds the concrete `grok` provider for Grok Build history.
  Protocol 7 clients get chats and search hits from the providers they read,
  filtered before paging, builder examples that select no `grok` agent, and a
  machine's `reread.agents` without a `grok` count; an analytical source
  containing Grok Build chats instead requires an upgrade, because silently
  omitting those rows would claim incomplete history was complete
  (`window::grok`, which composes with `window::custom`). Protocol 8 retains
  protocol 7's contract.
  Protocol 9 adds grouped ingestion and accepts up to 4,096 messages per
  append. Protocol 8 clients can still send the original single-command
  requests to the upgraded service. Protocol 9 retains protocol 8's contract.
  No release shipped at protocol 10. Protocol 11 removes the annotation
  API outright: the `/v1/annotations` routes, the stored-topics and
  chapter-names routes, the analytics selection's `topics` and `subjects`
  filters, chapter titles and summaries, and the graph's chapter, topic
  and subject kinds and their relations. A removal cannot grow the API,
  so the window moves past every contract that contained the surface:
  services at protocol 11 serve only protocol 10 and 11 clients, whose
  contracts are the post-removal one, and older clients receive the
  window's upgrade guidance. Selections and report definitions saved
  with the retired filters still decode; the filters select nothing.
- **The check.** `crates/mash-server/compatibility/protocol-N.json` keeps the
  contract of the latest release at each served protocol, and
  `every_served_protocol_keeps_its_contract` checks the current routes against
  each: every route, field and value an older client knew is still there, and
  nothing it would refuse is sent. This stands in for running the previous
  release's client against a new service in CI, which would need both
  releases' binaries and PostgreSQL and Qdrant for each pair.
- **At a release.** Write this protocol's contract with
  `MASH_WRITE_PROTOCOL_FIXTURE=1` on that test and land it first:
  `tools/release.sh` refuses a release whose fixture differs from
  `docs/internal/shared-server-openapi.json`. When raising `PROTOCOL`, keep
  the previous protocol's file, add the new one, and delete files below the
  oldest served protocol; the test names what is missing or left over.

## Ingestion and recovery

`POST /v1/ingestion` accepts typed `Upload` envelopes from
`mash_ingest::ingestion`. An envelope binds an instance, sequence and command
digest. The client seals immutable commands in its durable queue before
sending them. It records each matching receipt and removes its pending
command in the same local transaction. A source checkpoint advances with
the receipt for its final command.

Commands start scans, begin source attempts, append messages, attachments or
lineage, commit/abort a source, observe/reject/remove sources and finish scans.
A pass sends its unchanged sources in `ObserveSources` batches of up to 1024,
one transaction each, to a service that has answered with protocol 2 or
later, and one `ObserveSource` each otherwise; it neither reads nor
re-checkpoints them.
Partial source attempts remain separate from visible history. PostgreSQL
validates each command and commits its effect with a replayable receipt.
A retry with the same identity and bytes recovers that receipt. Conflicting
bytes or sequence ordering are rejected. `POST /v1/ingestion/batch` accepts
up to 32 contiguous uploads from one installation and up to 32 MiB for the
request. They can span several sources. The service commits all new commands
and their receipts in one PostgreSQL transaction, refreshes search once if
needed, and returns the individual receipts in sequence order. A lost
response can be retried from the first command still in the queue. Delta
jobs stay separate so the client can resend the whole source if its commit
is rejected.

Source contributions remain distinct when physical files describe one chat.
Stable native identities and ancestry determine their canonical result.
Authoritative scan completion can reconcile missing contributions. Incomplete
scans and rejected sources preserve previous retained history and report
coverage separately from search readiness.

### Source deltas and applying by difference

Ingestion stays state-based: a source's contribution is always what its last
committed snapshot said, and a wrong guess costs a whole snapshot, never lost
or duplicated history. Two things keep a growing chat from being rewritten in
full on every change (GitHub #351).

- **The service applies a commit by difference.** Every stored source message
  carries a chain value, BLAKE3 of the previous value and of the message's
  JSON as the client sent it (`mash_ingest::ingestion::chain`), so equal
  chain values at an ordinal mean equal prefixes. `CommitSource` keeps the
  stored rows up to the first ordinal where the chains differ, replaces only
  the rest, and diffs the source's Claude lineage. The chat is then rebuilt
  from its contributions exactly as before (the selected source, or every
  Claude source reconciled), but written by difference (`history/writing.rs`):
  every message row stores a digest of all the values it was written with
  except its ordinal; an equal digest leaves the row alone (a changed ordinal
  alone is updated in place), a different one replaces the message, and a
  message the rebuilt chat no longer has is deleted, as the old
  delete-and-rewrite did. Each row also records a digest of what it was
  written from (the message, the chat's NUL flag, the writer's statement and
  code and the masking rules), so an equal message is kept without masking it
  again. Turns, the messages' turns, tool calls (with the program a shell
  call ran and its recorded exit status), references, working sessions,
  activity spans and the analytical projection are derived from the whole
  chat, as the write carries it rather than read back, and written by
  difference against what is stored, so they equal a fresh write
  (`history/activity.rs` holds the session and span rules). Derived rows
  carry a digest of their values and of the statement that wrote them
  (schema 49), and a write compares identifiers and digests rather than
  reading the rows back: for a 5,000-message chat grown by three messages
  that read was most of the derivations' cost. Each rule's
  version is stored on the chat (`sessions_version`, `spans_version`,
  `programs_version`); chats an older rule derived, or none, are derived
  again by a background pass the service starts, smallest first, and read
  as missing or stale until then. The pass never holds the machine lock
  while it reads or derives a chat: it reads each in a read-only snapshot,
  derives it in memory, and writes the rows in steps of 2,000 tool rows,
  each a short transaction that waits at most 5 seconds for the machine
  lock and first checks the chat still holds the messages it was derived
  from (`history/activity/backfill.rs`). A write or forget in between
  wins, and ingestion commits never queue behind a whole large chat. A first write of thousands of
  messages into tables without statistics analyzes them first. Tombstones are
  checked first, as before. Everything stays in
  the ingestion transaction with its receipt. Search refresh, which
  already compares each chat's documents with Qdrant and reuses vectors,
  publishes only the changed messages.
- **The client sends deltas.** For Claude Code and Codex sources the client
  keeps, per source, a base in its upload queue: the count of
  messages the service acknowledged and the chain values of the last 16.
  When it next reads the source it computes the new chain; where one of those
  values recurs at the same position, it begins the source with
  `base: {messages, chain}` and sends only the messages after it. A Claude
  Code lineage that lost no acknowledged entry is sent as the entries that
  changed, with `base.lineage`, the digest of the whole lineage: the service
  applies them and rejects the commit unless what it then holds has that
  digest. The service checks the base in the commit transaction
  against its stored chain, the contribution's chat and its interpretation
  version; a mismatch (a forget, a retired machine, a rewrite, an earlier
  interpretation) rejects the commit like any rejected source, keeping the
  stored contribution, and the client then sends the whole source in the
  same pass. The client keeps a base in the transaction that records the
  commit's `Applied` receipt and deletes it in the one that records any
  other outcome; a missing or outdated base only costs a whole snapshot,
  because the service, not
  the client, decides whether the base holds. A reread, an interpretation or
  recipe change and every other agent send whole sources. `base` is an
  optional request field of protocol 2; `base.lineage` requires protocol 3.
  The client checks the service's protocol before preparing sources and
  preserves pending uploads when an older service refuses it. A stale delta is answered with
  the ordinary `Rejected` outcome, so no response enum grows.

- **The client reads from where it stopped.** Parsing a Claude Code or Codex
  file is a fold over its records that can stop after any complete record and
  resume there (`mash_ingest::parsers::State`). Each read keeps a small
  manifest at the file's last complete record beside the upload queue,
  and appends new messages, identity keys and changed ancestry to its log
  (`mash_ingest::resume`), with a digest of every source byte through that
  point. The next read hashes the retained prefix and, if it matches,
  copies and parses only what follows, when the same build reads it and the
  last whole parse is under a day old. Anything else parses the whole file.
  Boundary windows alone cannot detect an interior rewrite followed by an
  append. The full prefix is verified again before accepting the source, so
  rewrites during the read are detected too.
  The log is synced before publishing the manifest's retained
  length; an unpublished tail is discarded on reopening. Replacing a log
  first removes the old manifest, so an interruption costs a whole read.
  Repeated ancestry changes eventually compact the log through that same
  ordering. A pass still loads the retained log, but writes only its new
  entries and the manifest. Each message's digest as sent is kept too, so finding a delta's
  base does not mask the whole source again. Both are caches of the client's
  own reading, never of what the service holds.

The append-only cache was measured on the same real files on December 13,
2026 (release build, private copies on Xenia). Adding 300 records to the
148 MB Claude file added 14 messages and wrote 15,461 cache bytes, instead of
rewriting its 27 MB cache; adding ten records to the 619 MB Codex file wrote
3,113 bytes, instead of its 109 MB cache. With the full retained-prefix check,
the resumed parses took 749 ms and 1,793 ms respectively, against 1,510 ms
and 3,579 ms for independent whole parses, with identical results.
These are measurements, not latency guarantees:
the log is still read whole and file synchronization depends on disk load.

What this does not change: the service still reads a changed source's stored
messages whole and reconciles the chat from them, and derives it from all of
its messages. On a generated 20,000-message Codex chat (`examples/ingestion_measure.rs`,
release build, disposable PostgreSQL) committing it with three more messages
took 17.4 s and 139 MB of WAL rewriting 215,000 rows before #351; it now
takes 0.9 s and writes 17 rows, with a few kilobytes uploaded instead of 31
MB, and the chat's first write 17 s instead of 3 minutes. On Xenia's longest
sessions, read-only, a pass that found a few new records takes 1.4 to 3.0 s
instead of 3.2 to 6.9 s (Claude Code, 148 and 317 MB) and 1.8 s instead of
26 s (Codex, 619 MB), and uploads 2 to 14 kB for up to 14 new messages
instead of 0.76 MB (`examples/delta_measure.rs`, `examples/resume_measure.rs`). The bounded model is
`protocol/SourceDelta.tla`.

Authentication and mutation admission precede body buffering. Admitted work
holds its capacity and machine guard through completion, including after a
requester disconnects. Waiting work has its own bounded queue and deadline.
Disconnecting leaves an outcome to reconcile through its durable receipt.

A visible canonical change commits before Qdrant synchronization.
Certification names the exact canonical revision and selected view settings.
Failures leave canonical reads available and search explicitly unready.
Service replay rebuilds views from retained PostgreSQL data with compatible
model assets. The bounded models and their implementation mappings live in
[protocol/README.md](../../protocol/README.md).

## Canonical reads and machine selection

`POST /v1/chats` lists metadata without inference, message bodies or vectors.
Its typed filters select providers, nodes, title text and activity bounds.
Results are deduplicated and sorted before paging. Missing sort values follow
known values, with deterministic identity tie-breakers. Pages are stable while
the retained history is unchanged.

CLI and MCP use this same service through the application core. Default reads
cover the authorized group. `--local` selects the authenticated machine's
retained history. `--node` selects a named machine. Historical `shared`
response fields remain where required by the Raycast compatibility contract.

Canonical reads require neither completed search views nor inference assets.
Metadata, transcript, attachment and archive reads use PostgreSQL. Readiness
checks keep canonical schema state distinct from Qdrant certification.

### Tool calls and results

Canonical messages retain structured tool calls, results and available model
and execution metadata. Input remains typed opaque provider JSON, with
credential masking applied at the configured boundaries. Transcript views
return this context. Search projections exclude tool commands and outputs.

The provider evidence and analytical pairing rules are maintained in
[agent history architecture](agent-history.md). A parser interpretation change
requires a new native scan to recover fields absent from retained history.

#### Published subagent markers

Canonical chats retain their subagent marker, including available parent chat,
label, role, depth, completion and spawning-call evidence. Service chat catalogs
and search results carry that metadata. Source replacement reconciles the
marker together with its chat. Native source replay is required to recover a
marker discarded by an earlier parser.

## Analytical queries

The service exposes schema, catalog, source, revision and query operations.
SQL executes through a separate restricted reader pool over versioned masked
logical views. Authorization is bound to protected backend context before
execution; that context lives in an unlogged table (`mash.analytics_context`,
schema 50), since its rows last one request and a synchronous commit of each
made requests wait on disk flushes. Parameterized queries are read-only and
have bounded execution, rows and output bytes. The statements every request
runs for its provenance (source revisions, undated messages, coverage of
derived fields, the NUL warning) are planned with hash joins: their scoped
chats are estimated at a few rows, and a nested loop then compared every
candidate message with every chat, an undated count of 20 ms taking 2.9 s.

Results include selected source identities, revisions and coverage. The Mash
server performs numerical work under the authenticated analysis route. Each
client renders the chart hint returned with the rows.

## Annotation

Annotation is service work the person starts (`crates/mash-server/src/annotations.rs`).
The server configuration's `[annotation]` table names the OpenAI-compatible
service, the key's environment variable (or the copy in `~/.mash/node.env`),
the model and, per group, `max_chats_per_run` (default 200, at most 1000) and
an optional `monthly_token_limit`; a group it does not name cannot annotate.
The service on this computer writes the table from the node's `[assistant]`
when it sets `annotate = true` (`crates/mash-host/src/annotation.rs`): natively with
the node's own key variable, written each time the owner starts, which
`services start` restarts when the table it wants differs from the one
written; in containers into the stack's `server.toml` with `token_env =
"MASH_ANNOTATION_KEY"`, the key in the stack's private `.env` and
`MASH_SERVER_REVISION`, a digest of `server.toml` that the server's container
is given so Compose recreates it when the file changes. A test keeps the two
tables the same but for the variable. A release bundle's `install.sh` keeps an
operator's `MASH_ANNOTATION_KEY` and writes the revision.

| Route | Does |
| --- | --- |
| `POST /v1/annotations/estimate` | A selection (a `QueryScope` with machines, or up to 1000 named chats, and `retry_failed`) as chats to send, already current, failed before and excluded, estimated tokens from stored dialogue lengths, an approximate cost from the service's `/models` prices when listed, the group's limits and a `token` digest of the plan. Reads only. |
| `POST /v1/annotations/runs` | Starts a run for the selection and `token`; a different plan answers 409 and nothing starts. One run per group. |
| `POST /v1/annotations/runs/status` | The group's running or latest run, and `enabled`. A run marked running that this process does not hold reads as interrupted. |
| `POST /v1/annotations/runs/cancel` | Stops the run after its current chat. |
| `POST /v1/annotations/chat` | A chat's latest annotation with its state, `source` and `revision`, masked. |
| `POST /v1/annotations/correct` | The person's correction of a chat's latest annotation (`goal`, `outcome`, `remove` a friction or choice fact by its place, or `wrong`), against the `revision` the page read and with an `operation_id`. A different revision answers 409 and nothing changes; a repeated operation ID answers from its receipt. Calls no model. |
| `POST /v1/annotations/background` | Background annotation's state for the group (`off`, `unapproved`, `paused` with who and why, `limited` with `resumes_at`, `working`, `waiting`), the chats being sent with titles, `ready` and `active` counts, today's and this month's background spend against its token and dollar limits (`cost_estimated` when any of it is listed-price), the latest background run and the exclusions. Reads only. |
| `POST /v1/annotations/background/estimate` | What keeping every chat annotated with this version would send: backlog chats, tokens scaled from up to 200 measured, an approximate cost, days of the daily limit, and a `token` naming the version (annotator version, model, prompt digest) and limits. Reads only. |
| `POST /v1/annotations/background/change` | A typed decision: `approve` with the estimate's token (409 when the version or limits changed), `pause`, `resume`, `exclude` or `include` a project key, agent or chat. Answers the state. |

A run (`annotations/run.rs`) sends up to the group's `concurrency` chats at
once, each through two passes (`annotations/writer/`): for every chapter the
service finds (`found_chapters`) without a note for its boundaries, the
chapter's dialogue lines by ordinal range (`history/annotations/notes.rs`,
read under a two-minute statement limit), masked and selected within
16,000 characters, the person's first, go in one request whose note
(1 to 4 summary sentences, up to 3 friction moments and 4 choices, each
citing a line with its words, a choice the person's) is checked and kept at
once in `chapter_notes`/`chapter_note_items`; then one request over the
notes alone writes goal, outcome, 2 to 5 topic phrases, the summary and
chapter titles, whose facts name their note items in `sources`
(`<chapter's first message>#<ordinal>`). The store checks a note against
the chapter's lines and an annotation's chain against the notes
(`store/annotations/checks.rs`) before keeping. Titles and the summary go to
`chapter_names`/`chapter_summaries` when every chapter has a note; the
summary is one to four sentences, each naming the note sentences it rests
on, checked like the other claims (`check_summary`) and kept in
`chapter_summary_sentences`, which goes with its summary. `annotations/chat`
serves them as `summary` while the chapters they were written for stand,
and the `chat_summaries` analytical view has them.
Before admitting a chat the run holds back its estimated tokens from the
monthly limit and from the approved estimate plus the group's
`estimate_margin_percent` (default 20); spending past the latter, in tokens
or dollars, stops it with `over_estimate`; it stops for `Failure::{Refused, Credit, Unsupported,
Limited}` from the model client, five failed chats in a row, or the limit,
and otherwise records a chat's failure and goes on. Keeps lock the chat's
row (`annotations::lock_chat`, `FOR SHARE`), not the machine, so ingestion
of a large source elsewhere does not hold them up. `POST
/v1/annotations/summarize` is a run of one chat without an estimate token,
which older dashboards sent for Summarize; current ones start
Summarize as an ordinary run against its estimate. Background annotation (`annotations/background.rs`) is a
loop per opted-in group that sends small runs (`requested_by = schedule`,
`concurrency × 4` chats) of chats from `background_candidates`: quiet for
`idle_minutes` (last session end, else `updated_at`), without this
version's or the person's annotation for their fingerprint, not annotated
within the quiet time, not excluded (`mash.annotation_excluded`), not
marked. It runs only while the approved version equals the service's and
nothing paused it, with a `Budget` of the tightest of the day's and month's
background tokens (and dollars, where set) and the group's monthly limit; a
chat whose estimate exceeds a whole day's limit is recorded excluded. Each
chat is marked in `annotation_inflight` while sent; at startup
`recover_sending` records leftover marks as failed for the content they
were for, so a possibly charged request is never sent again by itself. A
`Stopped::Service` pauses the group with the reason; the person's own run
cancels the batch in flight and goes first. The model client reads each
reply's `usage.cost` and `completion_tokens_details.reasoning_tokens`
(`model/transport.rs`); runs keep `requests`, `reasoning_tokens`,
`charged_cost_usd` and `cost_estimated` (schema 52), and a run's
`cost_usd` is the charged amount plus listed-price estimates for requests
without one. A correction (`history/annotations/corrections.rs`) writes the
corrected annotation as a row of its own with `source = 'person'` for the same
annotator, version, model and content, under the machine's write lock and
with its receipt in `annotation_operations` in the same transaction; `source`
is part of the key (schema 51), so the model keeping that content again never
replaces it, and the person's row for the chat's current fingerprint is the
latest whatever was written after it. A chat marked wrong is a person row with
status `excluded`. Plans treat a person row for the current content as
current (or excluded) for every version, so it is not sent again. Forgetting
the chat deletes its corrections and receipts. Runs, annotations and facts
are schema 44; chapter notes, topic facts, sources and corrections schema 51;
the analytical views are
`annotations`, `annotation_facts`, `annotation_runs`, `chapter_notes` and
`chat_summaries`, and the builder's
`annotations` and `annotation_facts` grains, which clients before protocol 5
are not sent. The dashboard relays these routes at `/api/annotations/*`;
`/api/annotations/correct` only where it takes the person's decisions (the
machine itself, or a services configuration), like a memory review.

### Model gateway

`POST /v1/assistant/ask` takes `protocol::assistant::Question` with the
machine's credential and streams `protocol::assistant::Event` as server-sent
events. The service runs the read-only lookups and charges the group's model
budget. The caller supplies prior turns as part of each request. An optional
`X-Mash-Assistant-Conversation` header carries an opaque routing ID for
OpenRouter. The service scopes it to the authenticated group and machine
before forwarding it as `session_id`. Dropping the stream drops the work.

Every language-model request of the dashboard's (Mashy, report sections and
Your month, interpretations, question steps) goes to the service's gateway
(`crates/mash-server/src/assistant/`) with the machine's credential; the
service sends it on with the key of its `[assistant]` table, which only the
service holds. `GET /v1/assistant` (`protocol::assistant::AssistantStatus`)
says whether the caller's group may use it, with which models, reply
allowance, reasoning effort and dialect, and the group's spend this month
(input, output and, from protocol 5, `cached_input_tokens`: the input the
model service read from its prompt cache, which older services leave out);
the dashboard builds its `config::Assistant` from it
(`mash_app::core::assistant::through_service`). `GET
/v1/assistant/{dialect}/models` passes the model service's listing on, and
`POST /v1/assistant/{dialect}/chat/completions` forwards one request in the
upstream's own `OpenAI`-compatible dialect (`openai`, or `openrouter` on its
host), so the client keeps its orchestration and the body goes on as built.
The gateway accepts exactly the top-level fields Mash's client sends
(`assistant/request.rs`), a configured model, at most 200 messages, a 2 MiB
body, the lookups in `protocol::assistant::LOOKUPS` and the section writer's
`lookup` and no other, and a reply allowance up to `reflection_max_tokens`
(at least 16,000); it sets the configured reasoning effort, unless the
client turns reasoning off (a question's extract, read and answer do), which
it sends to OpenRouter, or elsewhere when reasoning is configured. Before sending
it holds the body's tokens and the allowance against the group's
`monthly_token_limit` and, at listed prices, `monthly_cost_limit_usd`, with
what requests in flight hold, and refuses with 429 when they would pass;
four requests at most are in flight. A request is sent once, without
redirects, within a time scaled from its allowance (90 seconds to 21
minutes); a stream passes through as it arrives (4 MiB at most), and a
refusal of the model service's passes on with its status. What each reply
reported (tokens, reasoning tokens, prompt tokens read from the service's
cache, `usage.cost`) is recorded in `mash.model_requests` (schema 54),
without text and with the machine that sent it, whose removal removes its
rows. Where no `usage.cost` was reported, cached prompt tokens are priced
at the listing's `input_cache_read` when it gives one; the analytical reader is granted
none of it. The service on a person's own computer is configured from the
node's `[assistant]` (`crates/mash-host/src/annotation.rs`).

### Topics

Topics group canonical, masked dialogue turns (`crates/mash-server/src/topics/`,
schema 57). The service starts maintenance after deployment admission, coalesces
canonical-write notifications, and checks every 30 seconds for imports, forgets
and machine-roster changes. Reads never build. Maintenance uses only the locally
installed search embedding model; missing local models, including remote-only
configurations, leave topics unavailable or stale without initiating remote work.
Explicit embedding operations retain their existing remote support.

Each input is a real turn's person-origin user and assistant dialogue, masked
through the canonical display projection and bounded to 2,048 characters. Tool
content is excluded. Cached vectors require the exact input fingerprint and
recipe. A build admits at most 20,000 turns and 64 MiB of input; exceeding either
bound refuses the whole build rather than publishing a prefix as complete.
Two groups may build at once. Numerical workers retain their admission permit
until they actually stop, including after the five-minute waiting deadline.

The hierarchy uses the existing spherical k-means and deterministic greedy
k-means++ kernel, previous-centroid seeds, cohesion, splitting and outlier policy
(`topics/dialogue_build.rs`). Upper centroids are weighted by underlying turns.
Keyword labels use c-TF-IDF over the masked dialogue without a model key. Stable
IDs use mutual half-overlap, each previous ID at most once; stored mappings
record retained, split, merged, ambiguous and unresolved identities. Existing
annotation hierarchies transition using actual source-qualified chat overlap.
Annotation phrases may attach to a chat's unique dialogue topic; they do not
create another topic membership catalog. Subjects remain their independent facet.

Publication compares the full authorized source roster (including empty
machines), committed source revisions, canonical input hash, recipe and expected
generation. The roster read fence and PostgreSQL SHARE locks on canonical input
tables remain held through the atomic generation swap. A changed certificate
publishes nothing. See [the publication model](../../protocol/README.md#dialogue-topic-publication)
for the lock boundary and failure assumptions. Forget removes dialogue evidence
and clears affected names; restricted views reject stale turn revisions and
tombstoned inputs immediately, before the next rebuild.

| Route | Does |
| --- | --- |
| `POST /v1/topics` | The stored topics of the chats a `scope` selects on `nodes` (all by default), broadest first, through the restricted `topics` view. Existing status fields report dialogue input coverage and why local embedding is unavailable. The response retains the protocol 6/7 wire shape. |

Subjects use the same tables with `kind = 'subject'` (one level, no
parent; ids, hierarchy row and placements per kind) and the same update at
the run's end: the subjects of choices (`annotation_facts` facet `choice`)
are spellings, compared lower-cased with spaces collapsed
(`subjects::spelling`). A new spelling joins the subject of the same
spelling, else of the nearest placed spelling at least 0.9 alike
(`subjects::JOIN`); rebuild triggers are those of topics. A rebuild
(`topics/subjects.rs`) embeds the distinct spellings, splits them into
neighbourhoods of about 40 by k-means and sends each neighbourhood of more
than one spelling to the service (`topics/merging.rs`), which returns
groups of spellings naming the same thing with a canonical title, every
spelling in one group and titles distinct; a spelling alone is its own
subject, named as spelled, unasked. Groups titled alike across
neighbourhoods are one subject. Ids and names are kept as for base topics;
`named_from` holds the chats of every spelling in the neighbourhood the
merge was shown. A merge reply that still fails stops the subjects' rebuild.
The estimate's `subjects` bounds it as one request per 40 mentions. Views:
`subjects`, `chat_subjects`, `subject_mentions`; coverage `subjects`; the
builder's `chat_subjects` grain (`subject_chats`) and selections by
`subjects`, both kept from clients before protocol 5 like their topic
counterparts.

`POST /v1/graph/neighbourhood` and `POST /v1/graph/find` (protocol 5) read
through the analytics reader with the node's key bound in each relation
they read (the links `graph_edges` describes): one node's links, capped per
kind of link and direction with the totals beyond, their labels, the
coverage of the derived fields links come from when the request sets
`coverage`, and nodes whose label contains a text. The dashboard relays them as
`/api/graph/neighbourhood` and `/api/graph/find`, masking labels and keys;
the MCP `explore_links` tool reads them. See
[graph explorer](graph-explorer.md).

`annotations/chat` carries the chat's kept phrases with their topic paths,
and its choice subjects with the subjects they were merged into, while its
annotation is current. The analytical views are `topics`,
`chat_topics`, `topic_phrases`, `dialogue_topic_members`, `topic_metadata` and
`topic_state`; selections take `topics`, and coverage
has `topic_hierarchy`. The builder's `chat_topics` grain and selections by
topics are not offered to clients before protocol 5. The dashboard relays
`/api/topics`; the MCP `annotate` tool's `topics` action reads it. The
service gets the models directory natively whenever it exists and in
containers through a read-only mount (`MASH_MODELS_DIR`, else `./models`).
The internal `HistoryStore::selected_dialogue_topics` consumer returns bounded
selected members, selected centroids, source identities, generation, recipe and
freshness. Labels and centroids are computed from the selected contributing
messages; neither global labels nor global centroids are borrowed into a subset.
Its certificate check does not certify a different binary's recipe: callers also
compare the returned recipe with the service's current maintenance recipe.
`tools/topic_planted.py` and the ignored legacy `topics::evaluation` test remain
annotation-builder evaluation tools; they do not certify dialogue maintenance.

## Insights chart operation

`POST /v1/analytics/runtime` handles chart validation, analysis, reflections and
reports in the service on the same route for current and previous clients.
Authentication and a shared two-request admission limit precede the bounded
257 MiB body read. A cancelled or timed-out Rust worker keeps its place until
the blocking work actually finishes.

Chart decoding also has a conservative 512 MiB estimated allocation guard,
checked before materializing rows; it refuses with analytical `input_too_large`.
This is a decoded-allocation admission bound, not a hard process RSS limit.
Integer cells must fit signed 64-bit bounds and are never rounded into floats;
overflow is `invalid_request`. Decimal strings remain unchanged. The handler
refuses duplicate record fields, duplicate column names and malformed row widths,
and validates all rows before trimming only the tail to fit the complete success
envelope's `limits.max_bytes`; metadata alone exceeding that budget returns
`result_too_large`. Historical chart `max_rows` remains accepted but ignored.
Malformed request models return `invalid_request`; refused chart predicates
return `invalid_chart`. These are analytical JSON failures, distinct from
transport or authentication failures.

## Insights preparation

The same route accepts Preview or Prepare with `request` and optional `nodes`,
without an uploaded `dataset`. It reads canonical data once through the same
group authorization, masking, client-capability fitting and usage recording as
`/v1/analytics/source`. Explicit application Prepare requests use this shape.
Preview returns the same coverage and provenance without the prepared text.

Current and previous clients' dataset envelopes remain accepted. The upload is
reduced to bounded selectors and a digest, then discarded. The service compares
its own full source and, at most, its request-text projection; it never executes
uploaded text. Absent and explicitly empty scopes stay distinct. Informational
source coverage is excluded from that comparison; other identities, content,
revisions, counters and normalized descriptive metadata must agree. Execution
and returned coverage come from the matching canonical source. A final same-node
revision read refuses changes during preparation with `source_changed`.

NMF and LDA fitting is retired. Current and previous clients' attempted fits,
including the historical absent-field NMF default, receive `invalid_options`
with an explicit retirement message before canonical reads or worker routing.
Focus or an embedding batch cannot bypass that refusal. Supplied categories
do not execute the historical topic-model setting and remain available.
Historical algorithm values and absent-field interpretation remain decodable
for saved results and protocol compatibility; existing results, charts, labels
and provenance are never refitted or renamed.
An `on_open` GET of a retired definition reads it without fitting or rewriting
its refresh setting; explicit refresh remains refused. Definitions still store
no materialized result, so this does not restore a historical disk cache.
Supplied categories run with or without semantic focus. They join embeddings
to canonical unit and guidance fingerprints, retain original source provenance
and focus exclusions, and keep stable `category:{id}` signatures. Their
provenance records the actual embedding recipe, model and device. Preparation
accounts for the live embedding batch before admitting canonical work.
Stored hierarchy reads use `/v1/analytics/topics`. The service refuses retired
discovery and cluster fits explicitly, and other supported Insights operations
run in the authenticated server.

Analysis decoding has a conservative 512 MiB allocation estimate before owned
dataset/embedding records, in addition to the 257 MiB body cap. This may refuse
inputs before the old byte cap and is not a hard RSS bound. Duplicate record
fields and unknown execution-agent selectors are refused. Prepare validates all
options but preserves its historical non-enforcement of `max_response_bytes`;
the complete envelope still has a hard 20 MiB transport cap, without trimming.
Topics also enforce their requested response budget on the complete envelope.
Cancellation and request timeouts retain their own analytical error categories.

New direct date pushdown uses the ceil of preparation's released float-millisecond
bound for inclusive start and exclusive end, followed by the core's original-date
filter. This retains fractional-end boundary rows the old app mapper excluded.
A direct interval whose bounds collapse to one millisecond is refused as
`invalid_options`; it is not widened. The legacy app/embedding source mapper
is unchanged, so its prepared text must not be interchanged with the new path
solely because source revisions match.

## Native reflections

The runtime route handles `reflection`, `reflection_prompts` and
`reflection_facts` for current and previous clients without Python. They share
authentication, the two-request admission limit, cancellation and the request's
deadline with the other native Insights operations. Files and numerical work
run on admitted blocking workers; dropping an HTTP waiter does not release a
worker's permit before it finishes.

Requests retain the existing period, machine filter and optional report scope.
An uploaded dataset describes a canonical selection and its digest, never the
history to measure. A cache miss reads masked canonical dialogue and verifies
that claim, accepting at most the released dialogue projection. Uploaded memory,
interruption counts and fingerprints cannot supply facts or authorize a cache
hit. The service reads memory, interruptions and period identity through its
restricted analytical reader. Incomplete optional memory facts stay unavailable
rather than becoming partial counts.

`reflection_prompts` returns the released bounded candidate prompts and kept-score
reuse counts. `reflection` measures context, validates an incoming writeup and
joins compatible paid scores before deriving friction. It makes no model calls.
The same scope keys, private files and locks preserve existing writeups and paid
scores in the configured `insights_reports_dir`, under the authenticated group's
hash. No path is accepted from a request. Missing storage permits measured
reads and supplied scores without persistence; saving a writeup then returns
`reports_unavailable`.

`reflection_facts` returns a valid cached reflection or a successful null result.
Cache identity comes from canonical period history and memory, the native build
revision and the actual saved-score bytes. A cache hit rechecks identity before
returning; a miss saves facts only when the before/after identities agree. The
native implementation never treats a Python facts copy as native output. Existing
writeups remain eligible for the released current/stale judgment, and disposing
of facts never discards paid scores.

After a canonical chat or memory forget commits, the server cleans the native
group's reflection files. It removes every facts
copy, affected writeups and temporary files, and trims affected chat scores while
retaining unrelated paid work. Admission and file work together have a 15-second
deadline. Cleanup failure is logged without reversing the canonical forget;
canonical identities still prevent stale facts from being reused.

## Usage log

The service records each history read it answers, once, at its route:
`/v1/search` (`search`), `/v1/view` (`view`), `/v1/chat` (`read_chat`),
`/v1/chats` (`list_chats`), `/v1/records` (`list_records`), `/v1/record`
(`get_record`) and `/v1/records/recall` (`recall_records`), and each
analytics request: `/v1/analytics/builder/query` (`analytics_measures`),
`/v1/analytics/query` (`analytics_query`) and `/v1/analytics/source`
(`analytics_source`, the scoped history reports and reflections read their
facts from). An analytics event keeps no text: its `parameters` name the
grain, measures, aggregates and groupings, or the relations a SQL statement
reads (`tables`, null when it does not parse), and the window (`all`, or
`start`, `end` and `days`) and whether chats were narrowed beyond it;
`result_count` is its rows (a source's chats) and `latency_ms` its time.
`SELECT parameters, avg(latency_ms) FROM usage WHERE operation LIKE
'analytics%' GROUP BY 1` shows which questions are slow, and so which derived
table to add next. Runtime requests are not themselves history reads. Rust
Preview, Prepare and supplied-category canonical source reads are recorded as
`analytics_source`. A chart check reads its supplied rows and adds no
history-read event. As-you-type
search (`/v1/search/typing`) and the dashboard's whole catalogue
(`/v1/catalog`) are not recorded: they repeat on every keystroke and refresh.
Nor is the needs-you queue (`/v1/records/queue`): it offers records nobody
asked for.
Handlers are in `crates/mash-server/src/usage.rs` and `reads.rs`; storage is
`crates/mash-history/src/history/usage.rs`, schema 27 and schema 37's nullable
`call_id` addition.

- **Caller.** The machine comes from the credential and its release from
  `x-mash-version`. Four optional headers (`mash_model::caller`) say the rest:
  `x-mash-caller` (`mcp`, `cli`, `dashboard`, `raycast`, `desktop`, `hook`, or
  another lowercase word, kept as sent), `x-mash-client`, `x-mash-client-version` and
  `x-mash-caller-session`. A value that is not printable ASCII of at most 128
  bytes is ignored, never refused, so no protocol change was needed and an
  older client is recorded without them. Each process names its caller once
  (`shared::client::caller`): the CLI as it starts, from `MASH_CLIENT`
  (Raycast sets `raycast`; the desktop app starts `mash dash` with `desktop`)
  and the agent environment; `mash mcp` from the client's `initialize`
  handshake; `mash dash` as the dashboard. A client named `mash-…-hook` is
  the plugin's own hook (`mash-file-hook` and `mash-session-hook` set
  `MASH_CLIENT` for the commands they run; `mash-recall-hook` is an MCP
  client name) and is recorded with kind `hook`. The calling chat's session is
  `CLAUDE_CODE_SESSION_ID`, which Claude Code gives the commands and MCP
  servers it starts, else `CODEX_THREAD_ID`, which Codex gives its shell
  commands; the dashboard never sends one.
- **Local call.** The optional `x-mash-call` header uses the same printable
  ASCII, trimming and 128-byte bound as the caller headers. Missing or invalid
  values become null. It is diagnostic data, never authorization or an
  idempotency key. A local trace generates a random 128-bit hex ID before its
  requests and carries it through async, blocking and explicitly carried
  tasks; concurrent traces have separate IDs even with the pooled HTTP client.
  The local `calls.call_id` and service `usage.call_id` expose the same value.
  If randomness is unavailable, the call proceeds without an ID. Schema 37
  appends the column to the released usage view; SQLite usage schema 4 adds
  it locally. Neither old row set is backfilled. The header changes no typed
  route, protocol number or protocol-2 fixture. One local call may issue many
  reads, each with its own service event ID and the same call ID.
- **What an event keeps.** Query words (masked with the credential masking
  used for displayed history, at most 4 KiB), the other request fields
  without text, vectors or the IDs a reference already holds (at most 4 KiB),
  outcome and error kind, the answer's item count, latency, and at most 50
  references `{node, chat, message, record, rank, via}`. Each names the
  machine holding the item as the answer says: a search hit without a
  machine is counted but not referenced; recall reads only the asking
  machine's memories today, so a recall across machines must name each
  item's machine. A `format: index` recall references the records its lines
  list, in order: what a session start or `mash status` was shown. A search's
  references are the service's lexical then semantic candidates, deduplicated;
  fusion and reranking happen on the client, whose local log keeps the shown
  order. A reference without `rank` was named by the request (the chat of a
  chat page, the chat a memory list was filtered by).
- **Writing.** Handlers send events to a bounded channel (1024); one task
  writes batches of up to 64 in a transaction, dropping events of machines
  without a `mash.machines` row. A full channel drops the event; recording
  never delays or fails the read.
- **Retention and forgetting.** Every hour the service deletes events older
  than `[usage] retention_days` (default 90) in batches of 5000. Forgetting
  a chat deletes, in the forget's transaction, every event of the group whose
  references name that chat on that machine (a GIN `jsonb_path_ops` index on
  `results`), and every event that machine made from the chat, whose
  `caller_session` is the chat's ID or its recorded `source_session`; forgetting a memory (`records::mutation::purge`) does the same
  for the memory. An event written while a forget commits is caught by the
  writer's own check after insert, and anything left by the hourly sweep; the
  `usage_results` view hides references to forgotten chats meanwhile, and
  `memory_reads` and `memory_misses` hide reads of forgotten memories and
  reads made from forgotten chats. Query
  words are not matched against forgotten text: they are the asker's words,
  removed with their event or by clearing. Removing a machine cascades to its
  events.
- **Clearing.** `POST /v1/usage/clear` deletes the caller's whole group log
  (any member may, as any member may forget a chat). `mash usage clear` calls
  it after clearing the local SQLite log.
- **Not history.** `mash export` does not include the log: an archive is the
  portable, replayable canonical history of one machine, and the log is an
  operational record of reads across machines whose references may not exist
  in the restoring service. It is not searched or replayed into Qdrant.

To compare offered search candidates with the client's final ranking, read
the service through its scoped analytics API, for example with `mash query
--sql` and this SQL (no chat or query text):

```sql
SELECT u.call_id,u.node,u.id AS usage_id,r.node AS result_node,
       r.chat_id,r.message_id,r.rank,r.via
FROM usage u JOIN usage_results r
  ON (r.usage_source_id,r.usage_id)=(u.source_id,u.id)
WHERE u.operation='search' AND u.call_id IS NOT NULL
ORDER BY u.occurred_at DESC,r.position LIMIT 100
```

On the originating machine, query `~/.mash/usage.sqlite3` with SQLite:

```sql
SELECT c.call_id,c.node,r.node AS result_node,r.id,r.position,
       r.score,r.fusion_score,r.rerank_score
FROM calls c JOIN call_results r ON r.call_id=c.id
WHERE c.call_id IS NOT NULL ORDER BY c.id DESC,r.position LIMIT 100;
```

The person or their script joins these outputs on the text `call_id`, then
matches machine-qualified result IDs; the service never reads the local
file or joins the logs. SQLite's `call_results.call_id` remains an integer
foreign key to `calls.id`, distinct from the shared `calls.call_id`. Keep the
service event ID when a call made several reads. Null IDs, independently
disabled recording, failed requests, dropped events and retention can leave
unmatched rows, and both result lists are bounded. The local log stays on
one machine; this correlation sends only its random ID with the ordinary
request, never its final scores or query diagnostics.

## Search and result context

Search carries client-computed query embeddings where needed and returns
candidates for bounded fusion and reranking. All selected machines use the same
service path. Semantic search requires a compatible service recipe and query
model. Context reads carry the machine-qualified message anchor.

Search defaults to `unit = "chats"` in CLI and MCP. Each chat result includes
its chat ID, provider, representative node, available title/project/repository
and chat timestamps, a ranking score, and up to three distinct matching
excerpts in relevance order. Each excerpt has a `message_id`, its own `node_id`,
role, timestamp, and relevance scores. Open an excerpt with `view MESSAGE_ID --context N --node NODE_ID`. Timestamps are
Unix milliseconds; unknown metadata is null. Search never returns an entire
chat automatically. A `view` response also names `chat_id`,
`message_count`, `omitted_before` and `omitted_after` (messages ordered before the
first or after the last returned one; other branches inside the window count in
neither), with a `notice` when either is non-zero.
Every returned message `id` in a `view` response is
itself a view anchor: to keep reading, view the first or last returned message
with the same machine selection. `--context` has no upper bound and bodies are
never truncated.

Lexical search treats query text as literal words, including URLs, dotted
names and hyphenated identifiers; double quotes require contiguous literal words
in each returned message or excerpt. Punctuation
is treated as literal input. Queries must contain a letter or number and
fit within 16,384 bytes. Explicit PR/issue references require that exact reference
in each returned excerpt/message, so `PR 180` cannot be replaced by `PR 183`
or an incidental numeric value of 180. PR and issue references remain distinct;
a complete reference URL also constrains its host and repository.
Use the metadata filters for Boolean scopes.
See [the search quality audit](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/docs/search-audit-2026-09-30.md) for measured failures
and remaining relevance limitations.

Chat retrieval considers up to 200 lexical and 200 semantic candidates per
index. It keeps up to six distinct candidate messages per chat. The ten chats
that rank best after fusion are chosen without inference, and their individual
evidence is reranked in one pass (at most 60 messages).
Each evidence document includes bounded text from its two nearest searchable
neighbours. Chats are grouped before applying `limit`;
their score is reciprocal rank of the best qualifying message plus a bounded
bonus for up to two additional qualifying excerpts. The bonus is smaller than
the gap to the next message rank, so weaker matches cannot push a chat above
one with stronger primary evidence. Scores express relative relevance, not probabilities.
Lexical matches and verified exact PR/issue references remain eligible outside
the reranking budget. Other semantic-only
matches qualify only after being evaluated by the reranker; unreranked neighbours
do not fill out chat results. Raw model logits are not calibrated probabilities,
so a negative score alone does not disqualify a semantic paraphrase. A query may
return fewer chats than requested. Message mode applies the same evidence gate.
Recency does not change ranking; use date filters to restrict history.
Copies with the same provider and chat ID are grouped across nodes;
identical role and whitespace-normalized message content earns no additional credit.
Replicas are collapsed before fusion and chat scoring; each excerpt's `copies`
lists alternate message/node references for viewing the same evidence. Independent chats
with different IDs remain separate.

Use `mash search QUERY --unit messages` or MCP `unit = "messages"` for full
individual message results with the existing 50-candidate and ten-message
reranking budgets. Copies with the same provider, chat, canonical message
ID, role and whitespace-normalized content occupy one message result, with
alternate view anchors in `copies`. Repeated content with different message IDs
and divergent copies remain separate. Replicas do not earn additional fusion
credit. `limit` counts the selected unit, and filters apply equally
to both modes before retrieval.

Search results are paged. `limit` (1–200) sets the page size and `offset`
(default 0) selects where the page starts in one final ranked list, which holds
at most 200 chats or 50 messages; an offset at or beyond that window is a usage
error. Responses include `next_offset`, the offset of the following page, or
null on the last page. Repeat the same search with that offset to continue.
Candidate retrieval, fusion and both reranking passes use fixed budgets that do
not depend on `limit` or `offset`, and qualification filters apply before the
page is cut, so for an unchanged index the pages of searches with the same filters partition the same ranking that one large page returns.
Boundaries are best effort when the index changes between requests, or when a context fetch fails between requests. Chat excerpts are bounded to 800 characters
plus ellipses, with a window around a query term when present. Results describe
the bounded candidate pool, not an exhaustive count of matches in each chat.
Unknown upstream metadata remains null.

Reranking uses batches of up to four documents grouped by length, reducing
inference overhead and padding between short and long candidates.
For messages longer than 2,400 characters, reranking uses a bounded window around
the first query term (or the start for semantic-only matches), keeping late lexical
evidence visible instead of always truncating the message's opening. `view` still
returns the canonical message.
Search projections exclude system/developer/tool messages, dedicated skill bodies,
and known injected instruction/context blocks. Ordinary Markdown examples remain
searchable. `view` retains canonical provider history. Existing candidates are
also filtered at query time; the next explicit `mash index` rescans source files
to refresh stored projections and titles. Native ingestion refreshes affected source checkpoints. Search never performs that refresh itself.

Use `search --local` to select this machine and `--node NODE_ID` for another
machine in the group. A failed service candidate request returns an error.
A later context failure preserves already retrieved evidence and reports its
partial context outcome. Models are installed explicitly with
`mash models install` on each host that performs inference.

Installation metadata is checked before loading models: the marker is limited to
1 MiB and 4,096 asset entries, revisions to 128 bytes, and each tokenizer/config
file to 16 MiB. Invalid paths, duplicate entries, wrong local dimensions and
missing or truncated assets return a model error recommending `mash models install`.
Hugging Face snapshot symlinks remain supported. Markers are published atomically
after installation checks, using a unique staging file for each installer.
Only one installer can run against a model directory at a time. A second
`models install` returns a retryable `model-busy` error (exit code 6); retry
after the active installer finishes. The operating system releases the lock
when the installer exits, so an interrupted process does not leave a stale lock.
Installers copy available assets into a separate generation, run SDK checks
there, then atomically select that generation. Failed or interrupted staging
keeps the previous installation available. Searches and indexers retain a lease
on their selected generation; an explicit installation collects abandoned and
retired generations once no reader holds them. The original flat cache is
retained so readers started before the first generation install can finish.
Reinstallation needs disk space for a second copy of the assets. This staging
also isolates mutable SDK revision references from the active cache.
Model downloads always use mash's selected model directory, even when `HF_HOME`
is set for another application. Set `--models-dir` to change mash's model location;
`HF_ENDPOINT` remains available for a Hugging Face mirror.
On Unix, installers flush the asset files and directories before activation,
then flush the marker's directory entry after activation. If that final flush
fails, the retryable error states that the installation is active but its
durability is unconfirmed. Both generations are retained; retry `models install`.
Activation errors also retain prepared assets until a later confirmed cleanup.
Other platforms retain atomic activation without these Unix flush barriers.

### Qdrant shared storage

Compose provisions PostgreSQL and Qdrant on a private storage network.
Server TOML names `database_url_env`, `analytics_database_url_env`,
`qdrant_url_env` and `qdrant_grpc_url_env`. An optional
`qdrant_api_key_env` supplies Qdrant authentication. Service configuration
and administration state live in `data_dir`.

Each group owns isolated Qdrant message and state collections. PostgreSQL owns
its machines, source contributions, canonical history, coverage, tombstones and
receipts. Back up PostgreSQL and the service state. Qdrant views can be replayed
from canonical history.

The [Compose guide](../../deployment/compose/README.md) contains the maintained
startup configuration and model mount example. Typical query policy is

```toml
[views.query.vector_search]
algorithm = "hnsw"
ef_runtime = 200

[views.query.groups.personal]
algorithm = "hnsw"
ef_runtime = 80
```

The server's `views.query.vector_search` controls retrieval from the existing
dense index. Defaults are persisted per group. Use `mash-server --server-config
server.toml --activate-query` to intentionally change existing defaults; conflicting
startup settings otherwise fail. Running API processes read the selected policy
on subsequent hybrid searches. This does not rebuild vectors, change views build
identity, or modify canonical history. The previous
top-level `qdrant_vector_index` table is rejected; move it to the table above.
Groups inherit the server default unless named in `views.query.groups.GROUP`.
Status exposes the selected policy in `group_views.vector_search`. Node-side
`views.query` still controls intent, fusion and result shape independently.

For a single hybrid search, use `--vector-search exact`, or
`--vector-search hnsw --hnsw-ef 80` (effort 1..4096, default 200).
MCP accepts `vector_search: {"algorithm":"hnsw","ef_runtime":80}`.
Overrides affect dense candidates and do not persist or rebuild
views. They require related-discussion intent and configured dense views. Omitting the override uses
the current persisted group default.

Shared views settings are persisted per group. Startup with conflicting build/model
settings fails. To deliberately replace the selected settings, update the server
TOML and start with `--activate-views --replay-views`, which re-embeds every node's
canonical PostgreSQL history on the API host. Old API settings fail closed, and dense search
requires compatible manifests across the group. This preserves canonical history
but interrupts dense search during replacement. See
[the activation contract](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/docs/silver-gold-configuration.md#durable-shared-group-configuration)
for publication races and remaining lifecycle gates.
Embedding dimension changes retain the same group and canonical history. Mash
prepares an additional named dense field in the existing collection, then the
same `--activate-views --replay-views` workflow selects and populates it.
The original dense field and lexical data are retained. Preparation alone does
not activate the new model; dense search requires current manifests after the
switch, while compatible metadata and lexical queries remain available.

Use an HTTPS origin and `qdrant_api_key_env` for hosted Qdrant. Endpoints cannot
contain credentials, paths, queries or fragments; redirects are disabled so keys
are not forwarded elsewhere. Qdrant credentials belong on the HTTP server.
Populating a group requires native ingestion or an archive import for each machine.
`qdrant_memory` selects a durable Qdrant 1.20+ storage profile. The default,
`durable`, pins the HNSW and word-search text indexes in RAM, preloads dense vectors into the
OS cache and keeps payloads cold on disk; search reads payloads only for returned
hits. The text index takes its placement when it is first built. Qdrant cannot pin dense vectors or payloads. Database files and the
write-ahead log remain on persistent disk. Cached dense vectors can still be
evicted under memory pressure; this is not a volatile RAM filesystem and does
not eliminate ingestion/optimizer disk writes.

The explicit `cached` profile preserves the previous placement: cached dense,
HNSW and text indexes with cold payloads. `cold` uses cold placement for those
components. Payload filter indexes retain Qdrant's own defaults. Pinning requires
enough RAM for the indexes, and optimizer conversion can temporarily increase
resource use.

Changing a profile on an existing group requires explicit activation:

```bash
mash-server --server-config /absolute/path/to/qdrant-server.toml --activate-memory
```

Mash validates the existing vector geometry, graph settings and payload schema
before updating placement. It preserves publications, canonical history, vectors
and retrieval policy; no reindexing is required. Activation can be rerun after
interruption. Subsequent starts with the selected profile omit the flag. Other
API processes must use the same configured profile when restarted.

Qdrant independently applies conversions through its optimizer, so the configured
policy can be visible before conversion finishes. Its
[memory-tier documentation](https://qdrant.tech/documentation/ops-configuration/memory-tiers/)
describes residency and low-memory behavior. Lower peak RAM and search latency
need workload-specific measurement.

Each group has an isolated message collection with named cosine dense vectors
and a BM25-scored full-text index on `unit.text`, plus a state collection for the group's
views configuration and each node's views certificate. Canonical history,
checkpoints, tombstones and chat catalogs live in PostgreSQL. Lexical retrieval is
a Qdrant `text` query on that index (`word` tokenizer, lowercased; k=1.2, b=0.75),
so document frequencies and the average length come from the collection rather
than a fixed 256-word reference. A `text_any` condition per query word requires
the word or one of its accepted prefix/typo alternatives; metadata filters do
not change the statistics. Deleted or rewritten points stay in the statistics
until Qdrant optimizes their segment. The `tokens` keyword field remains the
prefix/typo vocabulary and literal-verification evidence. All service retrieval uses this lexical ranking function.

Views schema 13 marks a group whose collection has the text index. Explicit
service setup builds the index from stored
payloads and upgrades a schema-12 group in place, keeping its views version and
certificates; readers fail closed until then. Collections created under schema
12 keep an unused `lexical` sparse vector configuration, and their old sparse
vectors disappear as documents are rewritten or views are rebuilt.
The existing application core still fuses, reranks, and groups message candidates.
All expressive filters apply inside Qdrant before candidate limits. HNSW is
approximate; exact mode stays available without rebuilding the collection.
Quantization is disabled. Foreign vector fields, incompatible vector settings,
or payload index types are rejected without deleting data. Dimension-specific
fields are prepared without changing the original vector space.

Each node's views record names the history revision it was certified against.
A canonical update clears the certificate, replaces changed documents in place, deletes
removed chats, and then recertifies; a crash between those steps leaves views
stale rather than wrong-and-current. Activation replaces the group configuration
point; API processes with superseded settings fail closed. Keep PostgreSQL on persistent, backed-up storage.

## Status and admin routes

`POST /v1/analytics/topics` is a distinct additive stored-hierarchy read,
available to current and previous protocol clients that explicitly request
it. Its strict `StoredTopicsQuery` accepts machine names and an analytical
selection; it never accepts a fitting method, topic count or uploaded vectors.
`StoredTopicsResult` format 1 includes stable IDs, selected-member centroids,
source-qualified turn/message evidence, canonical revision, generation,
recipe, current/stale/missing state and actual selected coverage. It does not
extend any legacy strict analysis-result model. The same typed application
request serves the dashboard and MCP `stored_topics` action without invoking
the report analysis route. The live authorization roster is fenced during the
bounded canonical read. Reads have a 30-second deadline and 16-MiB response
bound; filtering never rebuilds or spends on model work.
An incompatible stored recipe exposes its certificate and coverage state,
but no old terms, vectors or members; older masking/preparation cannot be
assumed safe. A stale hierarchy with the current recipe may still show its
revision-matching selected members.

Legacy topic discovery and cluster fitting are explicitly refused, including
BERTopic. Supplied-category analyses remain distinct; historical result
readers retain their original semantics. No protocol number was raised for
this additive endpoint.

`GET /v1/status` answers any machine's ordinary token with its own group: the
server's build and start time and each machine's state, credential time,
four-character fingerprint of the stored hash, and what it published. A
machine that published also carries `search`: the readiness (`missing`,
`stale`, `ready`, or `disabled` for meaning search when the recipe has none)
of the server's word and meaning documents for it, from the same
`Store::readiness` that `/v1/freshness` reports, so the two never disagree.
The server records no failure state or build time for views, so neither is
reported. It names no other group and holds no secret.

`/v1/admin/*` (`machines`, `add`, `replace`, `remove`, `delete`) takes only an
admin key (`mash-admin.…`), checked by its own gate before the token lookup;
a machine's token is never one, and an admin key is never a machine's token.
Keys live as BLAKE3 hashes in the added-machines file beside the server
configuration, with the audit of actions (key name, the `x-mash-from` machine
the request names, action, target). Wrong keys are counted server-wide: after
10 in a minute every admin request gets 429 until the minute ends. `delete`
needs `confirm` equal to the node name and a machine already removed.

Dashboards reach these through their typed service-management routes.
The admin key is kept in `~/.mash/admin.env` and is used only by a dashboard
on its own machine or one every visitor signs in to; the three POST routes
also check the request's origin.

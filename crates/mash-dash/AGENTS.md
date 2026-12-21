# Dashboard server

Read the root guide first. The [dashboard frontend](../../dashboard/AGENTS.md) owns rendering and the [Mash service](../mash-server/AGENTS.md) owns model requests and annotations.

Connector controls apply to configured reader IDs. Enable, disable and restart
use the generation the page read and preserve checkpoints and history. The
dashboard can activate only reviewed signed packages staged by the operator
under the node's `connector-inbox`. Requests identify the package and its review.
Updates use the registry's pinned publisher. Require sign-in and the request's
own origin for both endpoints. Beyond loopback require a services configuration.

Fleet management is developer tooling only: keep the canonical
`tools/fleet.sh` Ansible workflow and its private inventory under development
tooling. Do not ship fleet configuration, multi-machine controls or fleet API
routes in the product or dashboard. Keep single-computer service setup,
start/stop, status/doctor and local service management.

Service management uses `mash dash --services-config PATH` with strict TOML,
an explicit local service allowlist and bearer authentication. Permit only
configured OS-supervisor targets; never accept command strings from browsers,
control agent-owned MCPs or mutate canonical history through supervisor routes.
Persist revision-bound request receipts before launching work, never resubmit
an ambiguous request, and keep command output and credentials server-side.
The settings page may rewrite only the node configuration's typed, offered
fields (indexed agents, history range, memory capture, credential
masking, Insights' home time zone as a validated IANA name, and the
assistant's switch, model, Your month's `reflection_model` and `annotate`
(whether the Mash service on this computer annotates with it, which the
service takes up when `mash services start` starts it again; the page says
so) where the file already configures one, never its address or key)
against a stated file revision; history locations come from the
machine's own detection, never from the browser. A dashboard bound beyond
loopback accepts those changes only with a services configuration.
The setup page asks what `mash init` asks, as typed choices only: which found
histories to index, the history range, and which installed agents (Claude
Code, Codex) to connect, against a stated file revision and through the same
core as `init`, where the agents' own CLIs do the connecting (or, for Cursor
alone, `init` writes Mash's two entries). It never takes a
history location, a command or a marketplace from the browser, and
runs where settings changes are accepted. The first index it offers is a
separate `mash index` process started from the dashboard's own executable; the
dashboard process still never indexes. Service dependencies are provisioned
through Compose, model downloads require `models install`, and memory
backfill requires its explicit workflow.

Setup leads with the service on this computer. Connecting to an existing
server is optional and saves only the connection after an administrator on
that server approves the matching request. The browser receives a comparison
code and an opaque request ID. The dashboard sends the enrollment secret to
the selected server, keeps the machine token on this computer, and uses the
existing server admin key for approval.

A report's question and Mashy's `ask` use one bounded direct-tool conversation
(`crates/mash-dash/src/insights/documents/question`), through the service's
assistant gateway. The same model chooses lookups and writes the answer;
independent lookups run together. The person consents to model use, and
`spend::Meter` and the gateway enforce the configured caps. At most eight
exchanges, twelve lookups, 512 KiB of conversation context, 96 KiB per tool
result and five minutes bound the conversation. The answer cites returned
evidence and takes totals from measurements. Saving a question keeps only
its wording at the person's request, never its answer or an executable plan.
Annotations are a derived cache kept by the chat's fingerprint, stale when
it changes, never exported, deleted with a forgotten chat, and served
through the scoped `annotations`, `annotation_facts` and `annotation_runs`
analytical views; a new prompt or model is a new version, never an
automatic re-spend. The dashboard only offers the controls (an estimate,
start, progress, cancel) and relays them with its machine credential. Mashy
is chat, not an agent: the model may
write text or ask for a lookup from a fixed read-only list enforced in code
(`search`, `list_chats`, `view`, `list_records`, typed `query_history`
requests that count messages by chat over a period, never its SQL form,
reading a chat's dialogue, `status`, which reports Mash's own readiness and
never repairs it, `docs`, which reads the user guides built into the
binary, and the question conversation's typed lookups over stored notes,
measured time, notes coverage, session handoffs, saved decisions, recorded
failures and later repository references). Search and activity accept a
project scope. `ask` puts a question to that conversation under the person's
consent and a hard cap on lookups per question. A passage the reader
selected on screen may accompany a question, as bounded data. Mashy also
writes the monthly reflection: the model gets the month's measured context
and only two of those lookups, reading a chat around a message or from its
start and searching within the month, at most ten in all, then writes; Mash
checks the draft and allows one correction turn naming the failing fields,
and saves nothing that still fails. A chat's summary and its chapters'
titles are written by the service's annotator from the chapters' notes
whenever an annotation run covers the chat: Summarize on a chat is that
run for the one chat, started after its estimate is shown, and is offered
only where the service annotates for the group; background annotation the
person opted into writes them too. A title
only ever comes from a model that read the chapter: a chapter without a
note shows its place and opening quote. The service keeps them as a
derived cache by chapter boundaries, and `forget` deletes them. Never give it a tool that writes,
runs commands, reads files or reaches the network, and do not adopt an agent
framework for it. The key stays in the service; lookups pass through output
masking; requests are bounded, single-attempt and never retried. The one
exception is a monthly reflection the page started writing by itself: when
Mashy's reply after its one correction is still not a reflection draft at all,
it gets one fresh conversation, reusing friction already scored; a writing the
reader asked for, and decision-service scoring, are never retried. Treat model
output as untrusted text and render it through the sanitizer. Mash still never
downloads or runs a model itself.
Service checks must not migrate databases. Keep process liveness, schema
compatibility and application readiness distinct. Persist action receipts before
calling a supervisor, never retry ambiguous mutations automatically, and keep
remote credentials server-side. History routes remain read-only, with four
exceptions. `POST /api/records/review` records the person's review of a memory
in the Needs you queue (keep, withdraw, this one holds, both hold, still
holds). It takes only that typed decision, never record text, evidence, a
chat or a forget, which stays a copied `/mash:forget` prompt. It is a POST
held to the request's own origin, behind sign-in, and accepted where settings
changes are. The request states the record's revision and the queue's; a
stale one is refused and never retried automatically. The dashboard relays it
with its machine credential to the service's review route, which commits the
review and its receipt in one transaction, so a repeated operation ID answers
with the stored result. `POST /api/projects/change` takes one of the person's
project decisions: join an address or folder to a project (Merge joins
another project's key), detach one, set a project's name, palette colour and
topic icon, or move memories between projects. It is held to the same origin,
sign-in and place as a review, takes only typed identifiers the service
already knows, never a command or a path to read, and states the revision of
`/api/projects` the page read (its names, styles and aliases, not its
counts); a stale page is refused with a conflict and nothing is retried. A
move is previewed first and its confirm names the preview, which the service
refuses if the selection changed. The dashboard relays it with its machine
credential to the service's `/v1/projects/change` or `/v1/records/move`.
`POST /api/annotations/start` starts the service's annotation of a report's
chats or of named chats, only with the token of the estimate the page showed
(`/api/annotations/estimate`, which reads only); a changed selection is
refused with a conflict. It and `/api/annotations/cancel` are held to the
same origin, sign-in and place as a review, and relayed with the machine
credential to `/v1/annotations/runs`. `POST /api/annotations/correct` takes
the person's correction of a chat's notes: another goal category or outcome,
a friction moment or choice removed by its place, or the notes marked wrong.
It takes only that typed decision, never text, is held to the same origin,
sign-in and place as a review, and states the notes' revision; a stale one
is refused and never retried. It is relayed with the machine credential to
`/v1/annotations/correct`, which writes the correction (`source = person`)
and its receipt in one transaction and calls no model; the model writing the
same chat content again never replaces it.

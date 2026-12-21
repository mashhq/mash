# Mash HTTP service and Insights

Read the root guide first. The [history database](../mash-history/AGENTS.md), [search index](../mash-search/AGENTS.md), and [dashboard server](../mash-dash/AGENTS.md) have their own guides.

The HTTP service has its own `mash-server` executable; keep its process
arguments separate from the local CLI and share the typed server implementation.
One protocol number versions the API between them: a service serves clients at
its protocol and the one before, the service upgrades first, and within that
window the API only grows (never rename, remove or retype, and never send a
field an older client refuses). Raise the number only to branch on it; see
"Protocol versions" in `docs/internal/shared-api.md`.

- The service keeps a usage log of the history reads it answers (search,
  view, chat pages, chat and memory lists, and analytics requests by measure,
  relation and window with no text), naming the caller from optional
  headers no client is required to send, in its own table beside history:
  never exported, searched or replayed, kept 90 days (`[usage]`), deleted
  with a forgotten chat (events naming it or made from it) or memory and by
  `mash usage clear`, and read only
  through the scoped `usage` analytical views. Its query text is history:
  it never leaves the service.
- The usage stream keeps service reads and client observations in one table.
  `usage` counts service reads and `usage_client` holds client observations.
  Match them by authenticated machine source and call ID. The local
  `~/.mash/usage.sqlite3` trace holds local diagnostics and the bounded outbox.
  Connected clients deliver eligible new diagnostics by default, including
  on upgrade. `[usage] upload_diagnostics = false` keeps diagnostics local.
  Query text, raw arguments and error messages stay in their original log.
  Clear and forget fence delayed delivery; local calls default to 90 days.
  Only the `mash` program writes the one in `~/.mash`, which it claims at
  its start (`usage::claim_home_log`); a test records beside a configuration
  it names or nowhere, and starts `mash` only through `mash_command()` or
  `mash_process()` in `cli/tests/support.rs`, which turn the log off. See
  "Tests and your own usage log" in `docs/internal/verification.md`.

- Use the authenticated Axum HTTP API for every history and search operation,
  including loopback installations. PostgreSQL commits canonical changes, source
  revisions and operation receipts atomically before Qdrant materialization.
  Clients advance ingestion checkpoints only after a matching acknowledgement.
  Preserve bounded durable pending uploads across interruptions, source
  contribution reconciliation and tombstone enforcement. Keep transaction and
  certification ordering explicit. Never restore SSH or peer-dashboard history
  fan-out, a client-owned canonical database or a second local search backend.

- Mash Insights is reflection: it helps a person understand and improve how
  they work with their agents. Its front page is "Your month", a reflection
  on a period; measures, SQL, themes, clusters and saved reports are the
  evidence behind it (the tabs after it in the dashboard), and agents keep the
  question-answering tools (`/mash:analyze`, `query_analytics`).
  Insights runs in the Rust service. The independent history connector SDK
  stays separate. Preserve analytical behavior, saved reports and paid work.
  The authenticated `/v1/analytics/runtime` route serves analysis and report
  operations in the Mash server. The server checks chart hints (`ChartSpec`,
  `visualization`) against their rows and each surface draws the result itself.
  Keep masking and schema validation at the service boundary and keep provider
  files and ingestion checkpoints outside the analytical contract.
  Logical views evolve independently of physical tables.
  Queries are parameterized and read-only, with bounded execution and output;
  enforce group scope and restricted database privileges independently of query
  text. Prevent external file/network access and extension loading through
  analytical queries. Preserve source identities, revisions and coverage.
  Use the separate restricted `mash_analytics_reader` PostgreSQL login for
  analytical execution, with its own server-side credential and bounded pool.
  Preserve the protected authorization context and security-barrier views.
  Saved report definitions retain queries and presentation settings; affected
  results and evidence must be invalidated when source history is forgotten.
  Deterministic analysis needs no model key. Model-assisted
  interpretation requires explicit opt-in and the user's configured service.
  Mash is the only writer of a reflection. Its facts come from measures each
  time it is shown; its written parts (headline, topics, observations, one
  thing to try, questions) are written by Mashy with the service's model
  (its `[assistant] reflection_model`, else `model`) when the page opens a
  month with chats and nothing written, once a month at a time, at most two
  at once, each request through the Mash service's assistant gateway, never
  retried by itself; a stale month is
  rewritten only when the reader asks, and a failure stays until they do.
  Asking for one is a derived cache, not a settings change: it needs sign-in
  and an allowed origin, not a services configuration.
  Agents read a month's facts (`analyze_history` action `reflection`) and
  never write reflections; a writeup anything but Mash saved reads as none.
  The only copy kept is a saved result, invalidated like any other when its
  history changes or is forgotten. Every claim cites the messages it rests
  on; the model names topics from the period's chats, and Mash counts their
  shares and checks every citation. Only explicit actions persist (Save
  memory, Draft skill, an AGENTS.md change the person's agent applies); the
  dashboard never writes files. Build the reflection's facts and checks in
  the Mash server. Never score, rank or compare people.

Mash calls a language model only from the Mash service, with the service's
own key, and only through its model client (`crates/mash-llm/src/lib.rs`, on Rig), with
the same guarantees everywhere: an opt-in service the configuration names,
bounded single-attempt requests that are never retried by themselves, masked
input, untrusted output that is schema-validated and citation-checked, and
no tool that writes, runs commands, reads files or reaches the network.
The authenticated MCP caller-tools route may return bounded requests for the
calling agent to consider. Mash owns no executor for those tools. A request
can name a tool set registered for the authenticated group or supply inline
declarations. Results are caller-supplied evidence and stay out of archive
citation validation. Keep the model gateway's own tool allowlist fixed.
What every kind of model work spends is estimated, reserved before each
request, capped and counted by one module, `crates/mash-llm/src/spend.rs`; do not add
another estimator, price cache or limit check. Work sent in more than one
request holds each on a `spend::Meter`, including an annotation run and
each request in a question conversation. Every prompt that writes prose about the
person (Summarize and annotation, topic names, a reflection's sections)
states `protocol::wording::RULE`, and that prose, never a quote copied from
a chat, is checked with `wording::gendered` before it is kept. Mashy
orchestrates questions in the service. Clients that make their own model
requests send them through the assistant gateway (`/v1/assistant/{dialect}/chat/completions`,
`crates/mash-server/src/assistant*`) with the machine credential: the
service's `[assistant]` table names the model service, its key's variable,
the models and, per group, monthly token and dollar limits; the gateway
admits only the fields Mash sends, the configured models, Mashy's fixed
lookups and the report lookup as tools and a bounded reply, holds the
request's likely tokens against the group's month before sending, and
records what was spent (`mash.model_requests`, no text). The service on the
person's computer is configured from the node's `[assistant]`; the switch
there turns Mashy off at once, other changes apply when the service next
starts. A key alone never enables it, and the dashboard holds no model key. Annotation uses it in the Mash service, only for a
group the service's `[annotation]` table names (the service, the model, the
key's environment variable, and per group a run size and monthly token
limit), when the person starts a run after its estimate or, where they
opted in, in the background (below): the
service reads each chat's dialogue by chapter within one budget, masked,
asks once with a reply constrained by a generated JSON Schema, checks every
claim and that its citation's quote is in a message of the chat (choices in
the person's own), allows one correction naming the failing fields, and
records what still fails as failed. A run the person or their agent
started stops admitting chats once its tokens or dollars would pass the
estimate they approved plus the group's margin, keeps what it wrote and
offers a new estimate for the rest.
Background annotation is the one model call Mash makes without being asked
each time. It is off by default and runs in the Mash service, never the
dashboard, only for a group whose `[annotation]` group has a `background`
table with its daily and monthly token limits and idle time (`services
start` writes it from the node's `[assistant.background]`, native and
Compose alike; the settings toggle edits that). Every safeguard is required:
it sends nothing until the person approves the current version (annotator
version, model and prompt digest) against its estimate, and a changed
version waits for a new approval, never an automatic re-spend; the person
pauses and resumes it, and the service pauses it with the reason shown
after a refusal every request would meet (key, credit, rate limit,
unsupported request, five chats failing in a row); the day's and month's
background spend (tokens, and dollars where limits name them) and the
group's monthly limit bound each chat before it is sent, with the running
totals shown, as charged where the service reports its charge and as
estimated from listed prices otherwise; it takes only chats quiet for the idle
time, without this version's annotation for their content, not annotated
within that time, and not left out by the person by project, agent or chat
(stored on the service, counted excluded by coverage and honoured by every
run); each chat is marked while sent, and a chat a stopped service left
marked is recorded as failed, never sent again by itself; keeps lock the
chat row and check tombstones, so a forget wins; input is masked; and the
person's own run goes first. It writes chapter notes, chat annotations,
summaries and titles (topic naming joins them when it lands), never
reports, memories or history. Its state, queue and spend appear in the
dashboard's settings, `mash status`, `doctor` and the `annotate` tool's
read-only `background` action; its decisions are typed POSTs held like a
correction.

Annotation is two passes in the service, each one bounded schema-constrained
request with one correction, never retried: a note per chapter (a few summary
sentences, its friction moments and the person's choices, each citing a
message of that chapter, read within a per-chapter budget, the person's
lines first), kept by the chapter's boundaries so a closed chapter is noted
once and only a growing chat's last chapter again; then, over the notes
alone, the chat's goal, outcome, 2 to 5 short topic phrases, summary and
chapter titles, whose claims and summary sentences cite note items
(`sources`) and through them messages. Runs send a few chats at once (per group `concurrency`), hold back
chats in flight from the monthly limit, and stop only for the model
service (a refused key, credit, an unsupported request, a rate limit) or
five chats failing in a row; a chat's own failure is recorded and the run
goes on. Writes of notes, annotations and corrections lock only the chat's
row, never the machine.

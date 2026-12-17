# mash development instructions

## Product boundary

Read [PILLARS.md](PILLARS.md) first: what Mash is for. Every change should
serve at least one pillar; question work that serves none.

mash is a Rust CLI with JSON output and stdio MCP server for agent histories.
The architecture uses one authenticated Mash service, a PostgreSQL history
database and a derived Qdrant search index. A shared service on a server runs
all three through `deployment/compose`, with persistent disk volumes and
explicit resource limits; the service on the computer you work at runs them
natively on Linux and Apple-silicon macOS and through the same Compose files
on Windows; Intel macOS is not supported. A release publishes that stack as a service bundle
(`tools/service-bundle.sh`, the asset `mash-service.tar.gz`) with the two Mash
images on `ghcr.io/mashhq`; the bundle's `install.sh` generates credentials
once, keeps them and every data volume on an upgrade, and never deletes data.
Building the images from a checkout uses `compose.build.yaml`. It binds Mash to loopback for one machine or to an explicitly
configured private address for multiple clients. Track remaining migration
work in `docs/internal/postgres-service.md` and `mash-4cph`.
Remove superseded local/shared storage paths as their replacements are verified.
Use “Mash server”, “history database”, “search index” and machine filters in the
product. The dashboard is part of this migration, including setup and Insights.
Node and server configuration is strict TOML only. Do not add JSON compatibility or conversion.
Keep the CLI command surface limited to `init`, `index`, `search`, `list-chats`, `view`,
`status`, `doctor` (read-only: names what is wrong and the repair), `forget`, `query` (read-only), `export`, `import`, `models install`, `services start [--runtime auto|native|docker|podman]` (sets up,
upgrades and starts the Mash service on this computer, bound to loopback, with
generated credentials kept in `~/.mash/service`. A new service on Linux and
Apple-silicon macOS runs natively: pinned, SHA-256-verified PostgreSQL and
Qdrant builds downloaded by this command alone, and the `mash-server` beside
`mash`, as this user's processes under one owner process, the internal
`mash __service-owner DIRECTORY`, which is not part of the command line.
On Windows it runs through Docker or Podman Compose from the files built into
the executable, as it does on Linux and Apple-silicon macOS when a container
runtime is named. Intel macOS is not supported: there the start, and
`insights install`, are refused for every runtime. The runtime is saved as `MASH_RUNTIME` and never changed or
mixed: history moves between runtimes only by `export` and `import`) with its
matching `services stop` (stops it; never deletes data), `insights install`
(the one command that first installs the Mash Insights runtime into a native
service: Mash's own pinned `uv`, a uv-managed Python and the locked packages,
built from the package embedded in `mash`; a container service already
includes it) with its matching `insights uninstall` (saved reports stay),
`uninstall` (a plan unless `--yes`: removes Mash's
services, agent connections, index, models and configuration, never the executable,
the agents' own histories or files in `~/.mash` it did not create), `mcp`, and `dash`
(the local web dashboard: history is read-only but for the person's review of a memory that needs them and their project decisions; service management is opt-in),
with `dash remote` to keep it running behind a sign-in at a private Tailscale
address.
The desktop app (`desktop/`, Tauri 2) is a window onto `mash dash`: it bundles
the `mash` binary, runs the dashboard on loopback and loads it like a browser
would. Keep it that thin. Never give it pages, API routes or behaviour of its
own; change the dashboard instead. It adds only engine start and stop,
`mash://` links (the dashboard's route behind the scheme), one window, a menu
bar icon and shortcut that show the dashboard's `#/quick` search panel,
sending other addresses to the browser, and updating itself: a stable and a
main channel, verified against a key built into the app, with the `mash`
command, the services and the agents' connections kept on the app's own
`mash` where the app can be found again (macOS). What else is installed is
judged by `mash doctor`, never by the app. See `docs/internal/desktop-app.md`.
The Raycast extension (`raycast/`) runs `mash search --live` and `mash view`
and opens chats with `mash://` links, or in their agent's own app with
`codex://` and `claude://` links; it reads only.
It is released separately through the Raycast Store, so installed copies meet
older and newer Mash: the commands it runs, the JSON fields it reads and the
`mash://` links it builds are listed in `raycast/contract.json` and tested
from both sides. Never remove, rename or retype anything listed there in one
step, and never edit the file to make a failing test pass; see
`docs/internal/raycast-contract.md`.
The HTTP service has its own `mash-server` executable; keep its process
arguments separate from the local CLI and share the typed server implementation.
One protocol number versions the API between them: a service serves clients at
its protocol and the one before, the service upgrades first, and within that
window the API only grows (never rename, remove or retype, and never send a
field an older client refuses). Raise the number only to branch on it; see
"Protocol versions" in `docs/internal/shared-api.md`.
Embedding uses the fastest engine available: Core ML inside Mash on Apple
Silicon and DirectML inside Mash on a Windows GPU (the defaults there;
DirectML falls back to the CPU before indexing starts when no usable GPU is
found, and `[embeddings] accelerated = false` turns it off), a configured remote
worker elsewhere, and the CPU last. Reranking defaults to the CPU everywhere,
with a remote worker when configured. The Core ML and DirectML reranking
workers are experimental and off unless configured: say so wherever they are
documented, and do not make them a default. Do not ship locally hosted NVIDIA
embedding/reranking services or their CUDA containers and dependency stacks.
Keep optional remote Modal deployment support: CUDA and inference dependencies
belong in its remote image, not the local install. Keep explicit opt-in,
authenticated bounded requests, exact recipes and no automatic billable retries.
Preserve CPU, Core ML and DirectML paths and their typed inference contracts.
`mash-server --reranking-worker ADDRESS` serves the reranking worker contract
(`deployment/reranking/openapi.json`) on loopback instead of the history service:
Core ML on Apple Silicon, DirectML on a Windows GPU, CPU elsewhere. GPU
reranking lives only in a worker, because loading a model onto the device
costs a one-shot search seconds.
With `[reranking] accelerated = true` (off by default; Apple Silicon and
Windows) a
search or warm-up that finds no worker starts one from its own executable with
the internal `__reranking-worker` argument, which is not part of either command
line. That worker holds a lock in the models directory, publishes its loopback
address and a generated token in a file private to the user, and exits after
15 idle minutes. Mash installs no supervisor for it, never waits for it, and
does not start it again within an hour of a Core ML failure.
`init` is first-run setup, the one command for a new computer: it writes configuration
for detected histories, registers Mash with agent CLIs through their own commands, and
indexes; it never downloads models. When it is about to index, no join string is given, the
configuration names no service but the one on this computer and none answers here, it does what `services
start` does first, interactively and with `--yes` alike: sets up or starts the service here,
which downloads the service's images the first time. It checks for a container runtime
before changing anything, never starts a service beside one configured elsewhere or with
`--no-index`, and `--no-services` forbids it. Only the terminal's `init` does this: the
dashboard's setup page never starts containers or downloads anything, and shows the command
instead. A terminal sees a start as four numbered steps read from Compose's `--progress json`
events, with the time so far; other output gets one line a step on standard error, and
Compose's own output is kept in `~/.mash/service/start.log`. Cursor is the one exception to "their own
commands", because its CLI has none for either step: `init` itself writes Mash's
own `mash` entry in `~/.cursor/mcp.json` and the folder
`~/.cursor/plugins/local/mash`, and nothing else of Cursor's. Do not extend
this to another agent.

- Use SQLx with its PostgreSQL driver on Tokio for canonical storage, pooling
  and migrations. Retire sqlc generation for canonical queries. Keep Rusqlite
  for read-only native agent databases and the local usage log. SQLite history
  migration is a one-off operator tool outside the core product and its
  dependency graph.
- The service owns the Qdrant engine and collection schema for lexical/vector
  search. Clients retain ingestion checkpoints and bounded pending uploads.
- PostgreSQL is the canonical history store for every configured group and
  machine. Scope primary keys and foreign keys accordingly. Search certification
  must match committed history and search recipes, and the index must remain
  replayable through `mash-server --replay-views`.
- The history database is PostgreSQL from its official builds, with no
  database image of our own. The contrib modules those builds ship (and the
  native service's pinned builds include) may be used. Any other extension is a cost-benefit decision for James: its packaging
  and upkeep on every platform Mash runs on (the native service's pinned,
  verified downloads on macOS and Linux, the containers on Windows, each new
  PostgreSQL major) against what it measurably buys; propose one with that
  measurement, never add one silently. Releases through 0.4 kept message
  analytics in a TimescaleDB hypertable; 0.5 made a clean break, because that
  upkeep outweighed about 12% of analytics speed. Its schema is created in
  one step, schema 23 (`crates/mash-history/migrations/`), which is the first
  supported baseline: a database that records an earlier schema is refused
  untouched (`crates/mash-history/src/history/supported.rs`), the Compose stack
  mounts new volumes (`history`, `search`) and leaves the earlier ones alone,
  and history comes back by indexing again or through export and import. Do
  not add code that reads or converts a pre-23 database.
- Model agent history directly as chats, messages, turns, and branch ancestry.
  Turns are derived on the service after every canonical write, never uploaded
  as client-owned canonical records.
  Keep message identity independent of display order and use stable message IDs
  for branch ancestry. Do not introduce a generic object model, external content
  connectors or connector ingress. Slack, Obsidian, and other
  non-agent content are outside the product boundary.
- The service keeps a usage log of the history reads it answers (search,
  view, chat pages, chat and memory lists, and analytics requests by measure,
  relation and window with no text), naming the caller from optional
  headers no client is required to send, in its own table beside history:
  never exported, searched or replayed, kept 90 days (`[usage]`), deleted
  with a forgotten chat (events naming it or made from it) or memory and by
  `mash usage clear`, and read only
  through the scoped `usage` analytical views. Its query text is history:
  it never leaves the service.
- The local usage log (`~/.mash/usage.sqlite3`) is the other of the two
  usage logs: this machine's SQLite diagnostic trace of every call it made,
  client failures and each search's final ranking with scores included, not
  history. It never leaves the machine, keeps 90 days by default (the node's
  `[usage] retention_days`) and follows `forget`, as the service's log does.
  Only the `mash` program writes the one in `~/.mash`, which it claims at
  its start (`usage::claim_home_log`); a test records beside a configuration
  it names or nowhere, and starts `mash` only through `mash_command()` or
  `mash_process()` in `cli/tests/support.rs`, which turn the log off. See
  "Tests and your own usage log" in `docs/internal/verification.md`.
- A project is a repository address in one spelling
  (`mash_model::project::address`) or a folder on one machine. Resolve
  membership at read through the group's `project_aliases`; never store a
  project on a chat or a record. Mash adds an alias by itself only for a
  rename (one folder, a new address that kept the name or owner); every other
  link, and every move of records (previewed, then confirmed against the
  preview's revision), is the person's, through the `projects` MCP tool or
  the dashboard's project screens.
  A chat's project is its address, else its main checkout's or its own
  folder; a project filter on search is resolved by the service into what
  chats recorded, so the search index never carries a project.
- Search covers dialogue only. Tool calls and their outputs remain in the history
  database for viewing, export and analytics. Do not add tool-output search.
  Typed references (#342) may take exact identifiers (a commit SHA, a PR or issue URL) from tool output; tool output text is never searched or stored for search.
- Use SQLx PostgreSQL migrations with monotonic versions and migration locking.
  Reject newer and unsupported schemas untouched. Keep released definitions
  immutable. One-off SQLite migration tooling must explicitly validate the
  inventoried source versions and decode their canonical format. Keep that
  tooling and its packed-text decoder outside the shipped product.
  Coordinate with stale writers and test interrupted upgrades, identity/history
  preservation and newer-schema rejection. Keep portable export/import and
  recoverable source files throughout the database cutover.
- History-schema changes must not automatically invalidate Qdrant. Preserve valid search
  data; use targeted payload, filter-index and supported settings updates.
  Recompute vectors only when their model or relevant input changes. Keep
  freshness checks truthful and search replayable from PostgreSQL. Start without a
  separate Qdrant migration framework; replacement collections serving alongside
  old collections are a possible later design, not a requirement.
- Use the authenticated Axum HTTP API for every history and search operation,
  including loopback installations. PostgreSQL commits canonical changes, source
  revisions and operation receipts atomically before Qdrant materialization.
  Clients advance ingestion checkpoints only after a matching acknowledgement.
  Preserve bounded durable pending uploads across interruptions, source
  contribution reconciliation and tombstone enforcement. Keep transaction and
  certification ordering explicit. Never restore SSH or peer-dashboard history
  fan-out, a client-owned canonical database or a second local search backend.
- Use the official Rust MCP SDK (rmcp) for the stdio server and call the same typed application core as the CLI.
  Keep CLI argument parsing/output and MCP protocol handling in thin wrappers;
  MCP must not construct CLI arguments or call CLI handlers.
- Keep cosine search, RRF, and bounded reranking. CPU reranking is the default
  and the offline path; an opt-in remote reranking worker may score a whole pass
  within a short bound, falling back to CPU for that pass with the reason in
  search diagnostics. Embedding inference defaults
  to local FastEmbed/Core ML; support explicitly configured remote batch inference
  through the same typed embedding contract. Keep query embeddings local and
  offline-capable. Remote inference must use authenticated bounded requests,
  validate the exact embedding recipe and results, and preserve compatible cached
  vectors. Never silently fall back or automatically retry ambiguous billable work.
- Qdrant publication uses the generated Tonic client with bounded protobuf requests,
  explicit completion checks and no automatic mutation retries or REST fallback.
  Reads and collection setup use the existing reqwest client and typed REST models, named dense
  vectors on Qdrant 1.20+. Word search ranks with BM25 on the `unit.text` full-text
  index (`word` tokenizer, matching Mash's own word boundaries); do not publish
  sparse vectors. The `tokens` payload field remains the prefix/typo vocabulary and
  literal-verification evidence. Default to HNSW vector retrieval with ef_runtime=200;
  permit explicit exact search. Never report uncertified views as current, and
  fail closed on incompatible existing schemas or superseded views settings.
- Do not add provider traits, registries, compatibility
  shims, alternate output modes, or a TUI. Portable canonical export/import
  is supported; exclude deployment credentials, models and provider files.
  Clearly document that exports preserve sensitive canonical history.
- Mash Insights is reflection: it helps a person understand and improve how
  they work with their agents. Its front page is "Your month", a reflection
  on a period; measures, SQL, themes, clusters and saved reports are the
  evidence behind it (the tabs after it in the dashboard), and agents keep the
  question-answering tools (`/mash:analyze`, `query_analytics`).
  The Insights migration (`mash-477u`) moves its implementation into the Rust
  service and removes both its Python runtime and its Python SDK. Do not keep
  `from mash import insights` as another client API. The independent history
  exporter SDK stays. Preserve the underlying analytical behavior and migrate
  saved reports and paid work. The Python runtime rules below describe the
  current implementation and apply only until that cutover.
  Mash Insights uses PostgreSQL analytical queries and the Python SDK in
  `insights/`, installed as `mash-insights` and imported with `from mash import insights`.
  PostgreSQL analytical queries execute through the service over versioned
  logical views. The Python SDK and numerical analysis obtain bounded results
  and canonical selections from that service. Keep masking and schema validation
  at the service boundary. Results are data with a renderer-neutral chart hint
  (`ChartSpec`, `visualization`) that each surface draws itself; the runtime
  checks the hint against the rows and never draws, renders or exports images.
  The numerical runtime ships in the Compose stack as
  the `insights` container, reached only through `mash-server`'s authenticated
  `/v1/analytics/runtime` route, which passes each request through unread with
  the name of the group's saved-report directory. A node that sets
  `[analytics].executable` runs a local runtime instead. The runtime
  authenticates nobody: keep it on the internal network and never publish its
  port. Keep provider files and ingestion checkpoints outside
  the analytical contract. Remove DuckDB and full-history JSON snapshot loading.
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
  the Python runtime; it may require `mash insights install`, and without the
  runtime the page shows its facts and the install step. Never score, rank or
  compare people.
- CLI and MCP call the typed application core, which accesses the authenticated
  service. `mash mcp` is a thin front that holds the agent's stdio session
  and forwards MCP to the installed `mash` in the internal `__mcp-back-end`
  mode, which serves the tools in one process. When the installed program
  changes, the front lets running calls finish, starts the new build, sends
  `tools/list_changed`, and keeps the session; a build that fails to start
  is reported, never silently replaced by the old one. The front reads no
  configuration and knows no tool but `mash_call`, its frozen way to reach
  tools a client's cached list lacks. Only the front's contract with back
  ends (`crates/mash-mcp/front.json`) is frozen: grow it, never rename,
  remove or retype it; ordinary tools change freely. See
  `docs/internal/mcp-front.md`.
- Support opt-in debounced synchronization only with `index --watch` in a
  separate process, plus the plugin's throttled one-shot SessionStart catch-up
  (a detached incremental `mash index`, opt-out with `MASH_AUTO_INDEX=off`). MCP reads the refreshed index and permits explicit indexing;
  it does not own watchers. `mash-fleet` may explicitly install opt-in user
  systemd/launchd supervision for `index --watch`; local setup never installs it.
  Superseded long-lived
  runtimes refuse new writes; already admitted operations may finish.
- Use concrete, enum-selected history adapters with typed input models. The
  provider set includes Claude Code, Codex, OpenCode, GitHub Copilot, Cursor,
  and Antigravity, plus one concrete `custom` inbox adapter for agent chats
  exported by other agents. Its versioned Rust contract admits only normalized
  chats and messages: atomic JSON snapshots or committed JSONL prefixes under
  per-exporter folders in `~/.mash/inbox`. Keep exporter identities namespaced,
  incomplete sources retained, and files, messages and diagnostics bounded.
  The independent Python `mash.exporter` package writes this contract, using
  Pydantic and filelock without depending on `mash-insights`;
  Rust-generated schema and fixtures are tested from both languages. It is not
  a service client, a daemon or a registry of third-party adapters. Non-agent
  content remains outside the product boundary.
  Read upstream application databases without writing to them; respect their
  WAL files and session identities. Keep provider settings in the enum-keyed
  collection shared by configuration, routing, watching, and ingestion. Do not
  add provider traits, registries, plugin systems, or guessed format aliases.
- Never download models outside the explicit `models install` command.
- The native service never uses or touches a PostgreSQL, Qdrant, Python or
  `uv` already on the machine, and nothing but `services start`, `init` and
  `insights install` downloads its programs. Its owner restarts a program only
  because it exited, with a capped pause and a crash-loop limit, never for
  being slow; the server starts last and stops first. Children are an enum
  with a concrete launch each (`crates/mash-host/src/native/children.rs`); do not add
  a service framework, and keep the container and native descriptions of the
  server's settings in step (a test compares them). Check it with
  `just native-check`.
- The Insights runtime on a loopback port authenticates with
  `MASH_INSIGHTS_TOKEN`, which only it and the Mash server are given; the
  Compose stack's runtime, reachable only by the server, has none.
  `init --yes` and the dashboard never install the runtime. The package
  embedded for `insights install` is the explicit list in
  `crates/mash-host/src/native/insights/source.rs`: add a file there when adding one
  under `insights/src` (a test fails otherwise).
- Install service dependencies through the explicit Compose workflow: `mash
  start` on the person's own computer, or `deployment/compose` on a server.
  Nothing else downloads or starts the service's containers. Qdrant image
  versions are pinned, and PostgreSQL and Qdrant stay on the internal storage
  network. Qdrant remains the service-owned search engine; Mash installs no
  standalone Qdrant.
  A complete loopback installation works without external networking after
  its dependencies and selected models are installed.
- Unsafe Rust is forbidden.

## Codebase discovery

Codebase Memory MCP is configured for this project in `.codex/config.toml`
and `.mcp.json`. Prefer its graph tools for structural code discovery:
`search_graph`, `trace_path`, `get_code_snippet`, and `get_architecture`.
At session start, confirm the `mash` project and current generation with
`list_projects` or `index_status`. Use task-directed verification and check
`check_index_coverage` for every evidence path before relying on graph results.
Read the reported source ranges when coverage is partial, stale, or unknown.
Use ordinary source searches for literals/configuration or when MCP is unavailable.
Refresh the graph after material source changes with `index_repository`.

## Implementation style

Prefer concrete functions and structs. External input returns typed JSON errors
and never panics. Await shared HTTP I/O and model-work boundaries. Keep Rusqlite,
parsing, and local inference on blocking workers; bound model work and serialize
MCP mutations while permitting read concurrency. Add a dependency only when it
is smaller and clearer than a local implementation of the required behavior.
Keep handwritten production files within 500 lines (`tools/check_file_lines.py`;
the files in its baseline may only shrink) and suppress long-function lints with
`#[expect]`, never `#[allow]`. Treat 450 lines as the point to reorganize, not
the limit as a target: a file that grows to 450 or more needs a growth review in
`tools/file-reviews/` (`--review-template PATH` starts one), so split it instead
along a real responsibility, into parts near half the limit, and write a review
only for a file that is one cohesive responsibility and would read worse split.
Never trim a file just under a threshold. The check's headroom line shows how
much room a change spent. Drive user services through `crates/mash-host/src/service.rs` and
put file, path and process plumbing in `mash-model`'s `platform` module.

Use typed Rust models for known serialized schemas throughout the application.
Use enums for providers, roles, phases, states, modes, and other known alternatives;
preserve unknown variants when external vocabularies are extensible. Keep generic
JSON limited to opaque provider tool payloads and SDK boundaries requiring it.

Use `apply_patch` for source edits. Preserve unrelated worktree changes. Do not
create compatibility copies or versioned replacement files.

## Documentation

Use `.agents/skills/mash-documentation/SKILL.md` for README/documentation work
and documentation updates accompanying user-visible behavior changes. Keep the
README focused on first-time setup and use; place technical reference in the
appropriate guide linked from `docs/README.md`.

## Dashboard front end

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
Mash calls a language model only from the Mash service, with the service's
own key, and only through its model client (`crates/mash-llm/src/lib.rs`, on Rig), with
the same guarantees everywhere: an opt-in service the configuration names,
bounded single-attempt requests that are never retried by themselves, masked
input, untrusted output that is schema-validated and citation-checked, and
no tool that writes, runs commands, reads files or reaches the network.
What every kind of model work spends is estimated, reserved before each
request, capped and counted by one module, `crates/mash-llm/src/spend.rs`; do not add
another estimator, price cache or limit check. Work sent in more than one
request holds each on a `spend::Meter` (an annotation run; a question's
ladder, one meter per phase). Every prompt that writes prose about the
person (Summarize and annotation, topic names, a reflection's sections)
states `protocol::wording::RULE`, and that prose, never a quote copied from
a chat, is checked with `wording::gendered` before it is kept. Mashy, report sections and
the monthly reflection, interpret and the question ladder keep their
orchestration in the dashboard (or the asking client) but send each request
through the service's assistant gateway (`/v1/assistant/{dialect}/chat/completions`,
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
The question ladder (`app/core/questions`) uses it for a report's own
question and Mashy's `ask`, through the service's assistant gateway: a plan the
model writes is data checked in code (fixed steps, caps, measures compiled
against the builder catalogue, slots resolved against the history's own
names); once the cheap steps run, every plan's remaining model work is
estimated (likely and most, planning included, with annotation's estimator
and calibration), shown in every surface's header with the actual cost, and
reserved against a ceiling; reading chats waits for the person's approval of
a budget, and other work stops at its estimate plus the group's
`estimate_margin_percent`, keeping what it has; the
answer cites messages and takes numbers only from counts. Saved questions
are methods, never answers, saved only at the person's request; the question
log keeps plan shapes, never the question's words, except when the person
marks an answer wrong.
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
binary, and the question ladder's own typed lookups over stored notes
(annotation facts and chapter notes), measured time (sessions and tool
activity) and how far notes cover a period, and `ask`, which puts a question to the
question ladder without ever approving a model's reading of chats), within a
hard cap per question. A passage the reader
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

`dashboard/` holds the front end for `mash dash`, a local web
dashboard (Beads mash-twg6; design mockup linked there). It uses Svelte 5, Vite,
TypeScript 7 (`svelte-check --tsgo`, with TypeScript 6 kept only as its
compatibility dependency), Tailwind CSS 4, shadcn-svelte components over bits-ui,
Phosphor icons (`phosphor-svelte`), pnpm, Biome and Vitest;
follow `.agents/skills/frontend-development-prefs/SKILL.md` and
`.agents/skills/typescript-coding-conventions/SKILL.md`. Interactive controls
(switches, dialogs, menus, segmented controls, tooltips, selects) are the kit in
`dashboard/src/lib/components/ui`: take a new one from there, adding it with
`pnpm dlx shadcn-svelte@latest add NAME`, never hand-build one, and style it only
through the theme's roles in `dashboard/src/theme/tokens.css`, never shadcn's
default palette or a literal colour (`theme.test.ts` checks). New styling goes
in Tailwind utility classes or a component's scoped `<style>`, using token
roles; the global stylesheets (`terminal.css`, `kit.css`, `semantics.css`,
`reading.css`, and the website's `site/src/styles/`) only shrink, which
`tools/check_css_budget.py` enforces against `tools/css-budget.json`: after
removing CSS run it with `--update`, and never raise a number without
`--allow-growth` and its reason. Draw every icon
through `dashboard/src/lib/components/Icon.svelte` with a glyph imported from
`phosphor-svelte/lib/NAMEIcon`, never a hand-drawn SVG; it takes the text colour.
Its weight is decided in `dashboard/src/lib/icon.svelte.ts` from the theme's
`--icon-weight-*` roles and is not set per icon: bold up to 15px, regular above,
light from 28px, and in dark one step heavier; `state="on"` fills the current
navigation item, the selected tab or segment and anything switched on, and
`state="strong"` bolds a warning, a failure and the icon on a primary button.
The website draws the same glyphs from `site/src/icons.ts`. TanStack Query owns
server-state caching and refresh; `dashboard/src/lib/api.ts` validates real API
responses. Keep submitted search results and displayed transcript text stable
until the reader requests an update, with one exception: live updates. The
dashboard reads `/api/events` (Server-Sent Events naming changed chat IDs and
their node, never text) and rereads through the ordinary routes. Local changes
are announced by `mash-server` on `/v1/events` after a canonical commit and
relayed by the dashboard with its machine credential. Use the same stream for
loopback and remote connections, with no local database revision polling or
indexing in the dashboard process. A missed announcement is repaired by
rereading through the ordinary service routes.
Lists of chats and memories follow it; an open memory record does not. An open transcript appends new messages only while the
reader is at the bottom of the chat and otherwise offers them; text already
shown never changes or moves by itself. Keep the stream bounded (stream cap,
heartbeats, capped IDs per event, client backoff) and behind the same sign-in
and host checks as the history routes. Before completing front-end changes, run `pnpm run lint`,
`pnpm knip` (unused files, exports and dependencies), `pnpm run check`,
`pnpm run test` and `pnpm run build` in `dashboard/`.
While editing, `pnpm test:changed` and `pnpm e2e:affected` run only the tests a
change can affect; see "Fast loops" in `docs/internal/verification.md`. Run one
spec at a time while editing, repeat only a test whose waiting you changed, and
take visual pictures once at the end for what the change affects: the merge
queue runs every spec and picture ("What an iteration runs").
Render all chat content as text or through a sanitizer; archived history is
untrusted.

Storybook (`dashboard/.storybook`, `pnpm storybook`) is the reference for what
the dashboard is made of; the wireframe canvas is for exploring new ideas. A
new or changed kit control or building block ships with its story
(`NAME.stories.svelte` beside it, which `src/stories/coverage.test.ts`
requires), and its states are shown in stories: one story or one labelled
case per state, not a description of it. Stories use made-up data only, the
demo's fixtures through `src/stories/fixtures.ts`, never real chat history,
and lay themselves out with scoped styles. See "Storybook" in
`docs/internal/development.md`.

The main pages of the dashboard and the site, and every Storybook story, are
compared with committed pictures (`bash tools/visual.sh`; see "Visual
baselines" in `docs/internal/verification.md`). A deliberate visual change must update the
baselines in the same change (`bash tools/visual.sh all --update`, then review
the pictures). Never update baselines to silence a difference you cannot
explain.

Keep linked preview servers available while the user reviews them. Build and
validate a replacement on a separate endpoint before sharing it; do not stop an
in-use preview as part of a test or rebuild. Record the preview PID, address,
startup time and log location under mash-artifacts. For reported browser failures,
correlate the recording's time with preview process lifecycles before assuming a
routing defect, and test the affected browser engine when available.

## Python conventions

Use `.agents/skills/python-coding-conventions/SKILL.md` when changing Python.
The same skill is linked under `.claude/skills` and `.codex/skills`.
Run Python through `uv`; use Ruff and `ty` for the affected modules and run
the full Python test suite before completing Python changes.

Dependency-free CI fixtures take precedence over library defaults in the skill. Keep existing stdlib
`argparse`/`json` entry points and canonical codecs where replacing them would
change pinned bytes, historical reproduction, or the dependency-free execution
contract. New validated records should be typed; new standalone tooling may use
Click, Pydantic and orjson when its environment explicitly provides them.

New research experiments use Optuna for registered trial selection/records and
MLflow for experiment tracking. Keep metadata in local SQLite and artifacts
under the private research directory; log parameters, provenance hashes and
aggregate results. Do not autolog or upload raw chat text, annotations, embeddings
or per-chat predictions to MLflow. Preserve frozen baselines and keep new
candidates separate. Do not rewrite historical studies just to add tracking.

## Verification

Tasks run through `just`: `just` alone lists every recipe by group (develop,
test, quality, deploy, release, design), and the recipes call the scripts in
`tools/` and the packages' own scripts. Add a task to the `justfile`.
Install just with `bash tools/install-just.sh`; see "Task runner" in
`docs/internal/development.md`.

### Protocol models

Use the bounded TLA+ models in `protocol/` when changing concurrency, retry or
acknowledgement semantics, crash recovery, publication revision guards,
tombstones, or ordering between history commits and views/certification writes.
Add a small model when a new protocol introduces consequential interleavings
that ordinary examples cannot cover. Parsers, presentation, ranking quality,
and routine sequential transformations generally belong in ordinary tests.

Keep models synchronized with the actual code. A change to a modeled protocol
must review its model, TLC configuration, source mapping and assumptions in
`protocol/README.md`, and update them together when semantics change. Match
atomic actions to real transaction, lock and awaited I/O boundaries; explicitly
model failures between separate durable writes. Do not assume extra locking,
atomicity, fairness, delivery guarantees or writer fencing to make checks pass.
If no model change is needed, record why in the change's validation evidence.

Run `just protocol-check` for protocol changes; install the pinned checker
explicitly with `just protocol-tools` when needed. The checker includes bounded
safety/liveness checks and named expected counterexamples that verify the
properties detect broken behavior. Keep source behavior, deliberate mutations,
and proposed contracts clearly distinguished. Record implementation/model gaps
in Beads with a reproducing trace; when fixing a gap, update its model status
and add a corresponding Rust boundary or fault-injection regression. Passing
TLC checks establish properties of the bounded model, not proof that Rust or
the backing services implement it. They supplement the existing focused tests.

### Implementation checks

Use Proptest for agent-history invariants across varied inputs or operation
sequences, with an independent expected state. Generated retries, rejections,
reopenings and archive round trips supplement named regressions.
Keep cases bounded in normal CI, reproduce failures with `PROPTEST_RNG_SEED`,
and promote shrunk failures to focused deterministic regressions. Property
tests do not replace public API or disposable backend tests.
Keep shrunk failures as named regressions. Run backend sequence tests against
disposable Qdrant services with explicit resource limits.

Use `just mutation-tools` then `just mutation-check` for focused test-quality
audits when changing critical validation/freshness guards or strengthening their
tests. Scope lives in `.cargo/mutants.toml`; keep the selected tests aligned with
the selected source. Inspect surviving mutants for missing assertions, invalid
test selection or equivalent behavior. Do not weaken production checks or add
blanket exclusions to obtain a score. Unviable mutants and timeouts are not
evidence that a test detected faulty behavior. Keep these audits manual rather
than adding them to every development iteration; see `docs/internal/verification.md`.

For failure ordering, prefer small per-instance test-only hooks at actual
durable boundaries. Assert persisted state and recovery after interruption;
distinguish simulated failures from process termination and power loss.

Use `just iterate 'test(changed_behavior)'` for the normal development loop:
formatting, Clippy, then explicitly selected nextest regressions. A missing or
empty selection fails; this mode never certifies full acceptance or builds an
optimized release. Preserve passing evidence until relevant inputs change.
Focused checks and relevant tooling fixtures are enough to commit and push.
After a rebase, re-run formatting, workspace Clippy and the tests touching the
files the rebase changed that the branch changes too (`tools/worktree.sh land`
prints them); leave the broad suites to the merge queue, which runs them on
the rebased commits. See "What an iteration runs" in `docs/internal/verification.md`.

`just iterate` is the fast path; use it instead of raw Cargo commands. It keeps
the warm incremental cache (the machine-wide Cargo configuration on Xenia turns
incremental compilation off and adds a compiler cache wrapper, which makes a
raw `cargo build-clif` after a one-line edit recompile the whole crate, about
90 seconds instead of 25). After the formatting check it runs Clippy and the
tests at the same time, as two `agent-test` jobs, and reports both; do not wrap
it in `agent-test` yourself. It builds and runs the unit tests of one crate: `mash-app` by default, or the
one `--package` names (`--package mash-dash`, `mash-ingest`, `mash-model`, `mash`,
or `all`). Name the crate the change and its tests are in: a dashboard edit
with `--package mash-dash` takes about 9 seconds and no crate more than about 21, and a filter that matches no
test in the chosen crate fails. Add `--targets all`,
or name a binary in the filter such as `binary(cli_contract)`, when the change
touches the CLI contract or another integration target; do so for public CLI/MCP
boundary changes. Use `just dev-build` for a debug `mash` to try by hand; it
prints the binary's path. A dashboard-only change needs no Rust build: run
`pnpm dev` in `dashboard/` against a running `mash dash` (see
`dashboard/README.md`). Measurements and the reasons are in
`docs/internal/development.md`.

Run `just validate-dev` once for a stable release batch, after focused checks
pass. It runs the broader gates without building a release binary. The release
runner reuses a receipt for identical source, toolchain and effective validation
inputs across commits; commit identity and `MASH_BUILD_REVISION` affect binary
stamping, not validation reuse. Never reuse a binary stamped for another release.
Do not repeat broad gates after every edit or push. Formatting and Clippy precede
expensive fixtures and broad tests, so cheap failures stop early.

Keep project logs, downloads, research captures and other durable work artifacts
under `/home/james/scratch/mash-artifacts`, outside Git. Do not use `/tmp/mash*`
for these artifacts. Earlier temporary artifacts were moved to
`/home/james/scratch/mash-artifacts/tmp-migration-2026-09-30`.
Use the persistent target and test temporary directories below for validation.

Each checkout has its own persistent Xenia target directory, which
`tools/target-dir.sh` prints: the main checkout's is
`/home/james/scratch/achi-targets/integrated`, a worktree's
`/home/james/scratch/achi-targets/NAME`. `just` recipes and `tools/pre-push.sh`
use it by default. Never point a worktree at another checkout's target: a
shared one served one worktree's compiled crates to another.
`tools/worktree.sh done NAME` removes the worktree's target and
`tools/worktree.sh targets --prune` removes any no worktree uses.

Use the persistent Xenia target and temp directories:
The raw broad commands below belong to release milestones; use the canonical
focused runner during ordinary implementation.

```bash
env TMPDIR=/home/james/scratch/achi-tmp \
  CARGO_TARGET_DIR="$(tools/target-dir.sh)" \
  CARGO_INCREMENTAL=0 cargo test-clif

env TMPDIR=/home/james/scratch/achi-tmp \
  CARGO_TARGET_DIR="$(tools/target-dir.sh)" \
  CARGO_INCREMENTAL=0 cargo clippy --all-targets -- -D warnings

cargo fmt --check

env TMPDIR=/home/james/scratch/achi-tmp \
  CARGO_TARGET_DIR="$(tools/target-dir.sh)" \
  CARGO_INCREMENTAL=0 cargo test --doc
```

The real-model integration test is ignored by default and requires an explicit
`MASH_TEST_MODELS_DIR` pointing at assets created by `mash models install`.
Keep full shared-backend validation on disposable services separate from
real-corpus benchmarks and bulk collection cleanup. Large Qdrant collection
deletion can delay unrelated requests and make short integration-test deadlines
fail. Give benchmarks their own backend instance and clean up only their owned
groups/collections after their process handles have completed.
The ignored `shared_backend_persisted_restart_contract` owns and restarts fresh
Qdrant containers, plus real API processes. Preload the
same image used by CI and set `MASH_TEST_SERVER_BINARY` to the built mash-server binary;
set `MASH_TEST_DOCKER_SG=1` on Xenia for Docker group access. It rediscovers host
ports after database restarts and never restarts the externally supplied test
services. CI also removes fixtures with its exact run-owner label if the test
fails or times out. This verifies acknowledged writes after graceful database
restart and SIGKILL process termination using the same persisted host storage,
not power-loss durability or failover.

Use `cargo build-clif`, `cargo run-clif`, and `cargo test-clif` for directed
diagnosis only, always with `CARGO_INCREMENTAL=1 RUSTC_WRAPPER=` and the
persistent target directory; use `just iterate` and `just dev-build` for
iteration. Keep formatting and Clippy
in that loop, and doctests at release milestones. On the installed
August 2026 nightly, Clippy needs `RUSTFLAGS=-Znext-solver=no` to avoid its known
async-code compiler crash.

The workspace is `mash` (the root package: the two executables' entry points, `build.rs` with the commit stamp, and the CLI contract tests in `cli/tests/`; keep it that thin, because every commit recompiles it), `mash-cli` (the `mash` command line, in `cli/`; `mash-server`'s process arguments are in `crates/mash-server/src/cli.rs`, so `mash` never links the service), `mash-app` (the application library, in `app/`) and the crates under `crates/` (`mash-query`, `mash-fleet`, `mash-model`, `mash-ingest`, `mash-storage`, `mash-search`, `mash-protocol`, `mash-history`, `mash-llm`, `mash-host`, `mash-mcp`, `mash-server`, `mash-dash`, and the test-only `mash-integration`). Each crate's files are under its own directory; `app/` holds only `mash-app`. `mash-protocol` is what clients and the service share (wire types, the service client, the upload queue, the analytics query language); `mash-history` is the service's PostgreSQL store, and only `mash-server` (and tests above it) may depend on it: `mash-app` and every client crate reach history through `mash-protocol` and never build SQLx. `mash-server` never depends on `mash-app`. Tests that index or search through `mash-app`'s core against a real service live in `mash-integration` (`crates/mash-integration/src/`), above both `mash-app` and `mash-server`, so `mash-app` has no `mash-server` dependency, not even for tests; the store's Qdrant tests in `crates/mash-history/src/qdrant/tests/`; canonical PostgreSQL tests in `crates/mash-history/src/history/`; see the crate table in `docs/internal/development.md`. A lower crate never refers to a higher one, and a new workspace crate must be added to the Cranelift aliases in `.cargo/config.toml`. Query-only iteration can use
`env CARGO_INCREMENTAL=1 RUSTC_WRAPPER= cargo test-clif -p mash-query`.
See [docs/crate-boundaries.md](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/docs/crate-boundaries.md); integrated search validation remains required
when changing query behavior.

For repeated unit-test edits, use the persistent target/temp directories above
with `CARGO_INCREMENTAL=1 RUSTC_WRAPPER= cargo test-clif --lib`, adding a focused
`-E` expression when appropriate. Warm incremental builds substantially reduce
small test-edit rebuild time on Xenia; the initial build is slower and uses more
disk cache. Bypass the local wrapper for this path because its incremental build
failed. Include public CLI/MCP or retrieval/publication boundary regressions in
the focused selection when changing those paths. Run broader CLI/MCP, real-model
and shared-backend acceptance at a release milestone when those paths are affected.
Do not treat a unit-only run as evidence for integration behavior or full acceptance.

## Git

`main` is the repository's only long-lived branch, and it is always green.
Work happens on short-lived `work/<name>` branches in their own worktrees and
lands on `main` through a pull request in GitHub's merge queue, which moves
`main` only to a commit the required checks passed on. Never push to `main`
directly; see Working in parallel.

## Working in parallel

Give every task or agent session its own worktree and short-lived branch:
`tools/worktree.sh new NAME` creates `../mash-worktrees/NAME` on `work/NAME`
from a fresh `origin/main` and prints its path. Work, commit and validate
there. Never edit the main checkout while another session is active: sessions
sharing one checkout stage each other's hunks, and a deploy or release run
from it picks up half-done files. `main` stays the only long-lived branch.

For work on the dashboard or the website, start a live preview with
`tools/worktree.sh preview NAME` (`--site` for the website) and give James the
address it prints, so he can watch the change from his phone; stop it with
`--stop` when the work is done. It shows made-up demo history. Never pass
`--real`, which shows real chat history to the whole tailnet, unless he asks.

Land finished work with `tools/worktree.sh land NAME --wait`. It rebases onto
`origin/main` (a conflict only in generated contract files is resolved, and
each generated file both sides changed is regenerated and committed; see
`tools/generate-contracts.sh`), runs `tools/pre-push.sh`, pushes the branch, opens its pull
request and puts it in the merge queue, then follows it until `main` has the
change. The queue runs the required checks on your commits rebased onto `main`
and whatever is queued ahead, which takes about twenty minutes for a Rust
change and two for one that touches only instructions. If it rejects the
change, `land` exits non-zero and names the failed checks with their
addresses; `main` is untouched. Fix the cause, commit and land again. Do not
push to `main` yourself, and do not use `land --direct`, which is an
administrator's way past the queue for an emergency James has named. Then
`tools/worktree.sh done NAME` removes the worktree and its merged branch. Deploy
and release only from the `_deploy` tree (`tools/worktree.sh deploy-tree`, a
detached checkout of `origin/main`) or another clean checkout at `origin/main`,
running `bash tools/fleet.sh` inside it.

Run `tools/install-hooks.sh` once per clone. Its pre-push hook runs the quick
checks CI would fail on, for the files the push changes, in a few seconds.
`git push --no-verify` skips it and is for emergencies only. The full procedure
is in `docs/internal/development.md`.

## Deployment

Deploy at an explicitly requested release or agreed stable-batch milestone, following
`.agents/skills/mash-deployment/SKILL.md` (linked under `.claude/skills` and
`.codex/skills`). A commit or push alone is not a deployment request. Batch small
validated changes; do not deploy ordinary implementation commits automatically.

Before a release build, run `bash tools/fleet.sh preflight TARGET...` or use
`deploy`, which includes that same preflight. It checks configured service
lifecycle, release records, authentication, install access and required APIs
before compiling or installing anything. All targets must declare read-only
`mash_deploy_preflight` commands; the legacy API installer uses
`check-dev-api.sh --deployment` for identity and write access, plus an explicit
check that its configured service manager agrees with the chosen installer.
The canonical runners select and synchronize the locked controller environment;
do not depend on a caller remembering `UV_PROJECT_ENVIRONMENT`.

Build once per platform and reuse the validated artifact for nodes on that platform.
Ordinary binary deployment must not run `index` automatically. Inspect
`status` for the configured service and pending uploads after installing. Refresh
only when the configured artifacts, source interpretation or publication target
need repair; do not skip required provider/privacy/schema migrations. A query-model
availability failure needs explicit model setup, rather than repeated indexing.
Keep background synchronization or explicit ingestion separate from redeployment.
See [docs/redeployment.md](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/docs/redeployment.md) for readiness checks, measured costs and pending delta work.

Run deployment and refresh directly with `bash tools/fleet.sh`, explicit targets
and the private Ansible inventory. The `mash-fleet` crate provides the fleet CLI
and RMCP readiness/refresh probe; it must not duplicate indexing or schema logic. Keep
deploy and refresh separate and raw command logs private. See deployment/README.md.

`deploy` installs the binaries CI built for the commit when it kept them and
compiles otherwise; `deploy --release vX.Y.Z` installs a release's assets. Cut
a release with `bash tools/release.sh VERSION` (cargo-release; `--dry-run`
rehearses it). See "Deploying built artifacts" in deployment/README.md and
"Deploying and releasing" in docs/internal/development.md.

## Agent work tracking


Use Beads (`bd`) for substantive work and discovered follow-ups. Its Dolt history
lives in the private `mashhq/mash-beads` repository, never in this one. On a fresh
clone, run `bd config set sync.remote git+https://github.com/mashhq/mash-beads.git`
and `bd bootstrap`; then run `bd prime` for the workflow and `bd ready` for available
tasks. Create focused issues, claim work with `bd update ID --status in_progress`,
record dependencies with `bd dep add`, and close issues only after validation.
Preserve existing issues. Beads uses a separate Dolt database; do not commit its
runtime files or credentials. Before finishing work, run `bd dolt commit` and
`bd dolt push` as well as committing and pushing the implementation.

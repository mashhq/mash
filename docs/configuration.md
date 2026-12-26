# Configure Ragabond

`mash init` creates the configuration file. Run `mash status` to see its
location, or select another file with `mash --config PATH status`. The file
must be TOML. Configure its provider roots and service connection.

```toml
version = 1

[providers.codex]
roots = ["/home/you/.codex/sessions"]

[providers.claude-code]
roots = ["/home/you/.claude/projects"]

[index]
since_days = 90

[server]
api_url = "http://127.0.0.1:8787"
group_id = "personal"
node_id = "desktop"
token_env = "MASH_NODE_TOKEN"
```

Set `MASH_NODE_TOKEN` to the machine credential created during
[service setup](local-search.md). To choose which histories Ragabond reads and
how far back it looks, [change dashboard settings](dashboard-settings.md).
To make those choices in a terminal, run `mash init` and choose
**Customize setup**. The wizard
preserves your other settings and keeps the previous file as a backup; comments
and formatting are regenerated.

## Choose histories and an age limit

Each provider listed under `[providers]` is indexed. Roots must be absolute
paths to that provider's history, not to the source-code project you want to
search. Use the paths detected by `mash init` or `mash status --installation`;
those above are examples. Original provider files are never modified.

`since_days` defaults to 90. To include all ages, replace it with
`all_history = true`; do not set both. One-off indexing flags such as
`--all-history` override the configured age selection.
[What happens when you shorten the history range](privacy.md#shorten-the-history-range)

## How indexing reads

`mash index` reads each agent's most recently changed histories first. It
parses up to three at once; on a fast disk that the computer has to itself,
more can be quicker:

```toml
[index]
parallel_reads = 6
```

It takes 1 to 16. One reads a history at a time, for a disk other work keeps
busy. Uploads go to the service in the same order whatever the number.

## Connected agents

`mash init` records the agents it connected:

```toml
[agents]
connected = ["claude-code", "codex"]
```

`mash status --installation` reports a listed agent as needing repair if its
Ragabond registration disappears, so remove an agent you disconnect on purpose.
Without this table, an agent is expected only while its own settings register
Ragabond. `mash init --no-agents` leaves the list as it is.

## Search defaults

```toml
[views.query]
unit = "chats"
limit = 20
intent = "exact-mention"
```

`intent` is `exact-mention` (every word, in any order, best matches first; the
default) or `related-discussion` (by meaning). CLI and MCP arguments override
these for one request. Changes take effect
without rebuilding. To search by meaning, follow
[semantic model setup](indexing.md#enable-semantic-search); changing `intent`
alone does not create dense search data.

## Local embeddings

Semantic search uses the all-MiniLM-L6-v2 model (384 dimensions). Install it
on the service host for indexing and on clients for query embeddings. Run
`mash models install` for the embedding and reranking models. See
[model setup](indexing.md#enable-semantic-search). A server needs the model
assets to rebuild search data from retained history.

## Embedding inference

The service owns indexing inference. Its `[embeddings]` settings belong in
`server.toml`. Query embeddings run on each client. The available engines are

1. On an Apple Silicon Mac, Core ML, inside Ragabond. This is the default there
   and needs no setting.
2. On Windows, your GPU through Windows ML or DirectML, inside Ragabond. See
   [GPU embedding on Windows](#gpu-embedding-on-windows).
3. Otherwise, your CPU.

An explicitly configured remote endpoint may implement Ragabond's bounded embedding
contract, including the optional Modal deployment in
`deployment/embeddings/README.md`. To use one, add:

```toml
[embeddings]
backend = "remote"
url = "https://embedding-worker.example/embed"
token_env = "MASH_EMBEDDING_TOKEN"
timeout_seconds = 120
```

This sends prepared searchable text to the worker, which may contain sensitive
conversation content. The worker gets no database access. Search-query
embeddings stay local, so semantic search still needs `mash models install`.

- Set the variable named by `token_env` in the Ragabond service environment.
  The endpoint must accept that credential as a bearer token. Its value is never
  written to configuration or status.
- `url` must be HTTPS unless the worker is on loopback.
- A failed request returns an error; Ragabond neither retries it nor switches to
  local inference. A timed-out request may still have incurred inference cost, so
  check the worker before retrying indexing. Existing matching vectors are
  reused.
- To return to local inference, remove the table or set only
  `backend = "local"`.

The worker must implement Ragabond's model-specific contract; an arbitrary
embedding API is not interchangeable. Changing the embedding recipe can require
rebuilding search data. The contract is described in
`deployment/embeddings/README.md` in the source repository. Its optional Modal
deployment installs GPU dependencies in the remote image, not on this computer.
Ragabond ships with local Windows ML, Core ML, DirectML, and CPU inference.

To keep small refreshes local, add `local_below` to the table:

```toml
local_below = 256
```

Batches with fewer new texts than this use the local model, which needs
`mash models install`; larger ones, such as a first index, go to the worker.
Both produce the same vectors. The maximum is 1024; without the key, every
batch goes to the worker. Inspect service activity and tracing for its inference
work and failures.

## The dashboard assistant

[Bondito](bondito.md) is an optional chat in the corner of the dashboard.
It answers questions about your history, and writes
[your month](insights.md#your-month) in Insights, using a model service and
API key you provide. The Ragabond service makes every model request with that
key; the dashboard asks the service with this computer's own credential and
never holds the key. The simplest way to set it up is from the dashboard’s
**settings**, which writes the table below and saves the key for you, then
`mash services start`, which configures the service on this computer from it.
To set it up by hand, add the service to your Ragabond configuration, set the
environment variable that holds your API key, and run `mash services start`.
With a [shared server](../deployment/compose/README.md#bondito), its operator
configures the model service instead, in the server's own `[assistant]` table.

```toml
[assistant]
base_url = "https://openrouter.ai/api/v1"
token_env = "MASH_ASSISTANT_KEY"
model = "anthropic/claude-haiku-5.5"
```

Any service that speaks the OpenAI chat-completions format works: a
provider's own API, a gateway such as [OpenRouter](https://openrouter.ai), or
a model server on your machine. The model must support tool calls and
streaming.

- `base_url` is the API's base; requests go to `chat/completions` beneath it.
  It must use HTTPS, or HTTP on loopback.
- `token_env` names the variable that holds the API key. Keep the key in
  `~/.mash/node.env`, one `NAME=key` line, readable only by you, where the
  Ragabond service on this computer finds it; a key entered in **settings** is
  saved there. A variable that is set when `mash services start` runs wins
  over the saved key. A service in containers is given the key in its private
  settings file, `~/.mash/service/.env`.
- `model` is the model's name as that service knows it.
- `reflection_model` (optional) is the model that writes your months, when it
  should be another, usually stronger, one than chat. Left out, `model`
  writes them.
- `enabled = false` switches Bondito off on this computer while keeping the
  rest of the table. It is on when the line is left out, and takes effect at
  once. A change to any other line takes effect when `mash services start`
  next runs.
- `annotate = true` (optional) lets the Ragabond service on this computer
  [annotate chats](insights.md#annotate-chats) with this same service, model
  and key when you start a run. It is separate from Bondito: annotation sends
  chats' dialogue from the service, and only after you confirm an estimate.
  **Settings** switches it, or edit the line and run `mash services start`:
  either way the service starts again to take it up. A service in containers
  (Docker or Podman, and every service on Windows) is given the key in its
  private settings file, `~/.mash/service/.env`; a service without them reads
  it where Bondito does.
- `[assistant.background]` (optional, needs `annotate = true`) lets that
  service [keep chats annotated in the background](insights.md#background-annotation)
  as they go quiet. It is off without the table, and both limits are
  required: `daily_token_limit` and `monthly_token_limit` are the tokens,
  input and output together, it may spend in a UTC day and month, and
  `idle_minutes` (60 unless set, 5 to 10080) is how long a chat must be quiet
  first. Nothing is sent until you approve its estimate in **Settings**, and
  the service takes a change up when `mash services start` runs:

  ```toml
  [assistant.background]
  daily_token_limit = 200000
  monthly_token_limit = 2000000
  idle_minutes = 60
  ```

  `daily_cost_limit_usd` and `monthly_cost_limit_usd` (optional, in
  dollars) bound it by money too, counted from what the service said it
  charged and, where it does not say, from its listed prices
  ([what annotation costs](insights.md#what-annotation-costs)).
- `reasoning_effort` (optional) accepts `"none"`, `"low"`, `"medium"` or `"high"` for
  services and models that support it. It applies to chat, reflections,
  summaries, Insights interpretation and report questions. Annotation has
  its own setting below. For example, add
  `reasoning_effort = "low"` when a reasoning model spends too much of its
  reply allowance thinking. Effort levels are preferences, not hard reasoning
  budgets; use `"none"` to disable reasoning when the model supports it.
  OpenRouter is sent it as `reasoning: {"effort": ...}`, the parameter it
  reads (it ignores a top-level `reasoning_effort`); other services as
  `reasoning_effort`. Leaving it out keeps the service's default.
  This does not increase Bondito's token limits or retry a failed request.
- `max_reasoning_tokens` (optional, 1,024 to 32,000) is a budget of
  reasoning tokens per request instead of an effort: set one or the other,
  not both. OpenRouter is sent it as `reasoning: {"max_tokens": N}`; other
  services take no budget, so it is not sent to them. Providers may reason
  past it.
- `annotation_reasoning_effort` (optional) is how much the model reasons
  when the service on this computer annotates (`annotate = true`):
  `"none"`, the default, or `"low"`, `"medium"` or `"high"`. Neither
  `reasoning_effort` nor `max_reasoning_tokens` reaches annotation, which
  reasons not at all unless this asks for it
  ([what annotation costs](insights.md#what-annotation-costs)).
- `reflection_max_tokens` (optional) sets the reply allowance for report writing,
  including reasoning. It defaults to `24000` and accepts `1` through `100000`.
  The first automatic writing of **Your month** divides this allowance among
  its written sections. Each section reserves room for one correction and
  charges every request's maximum against its allowance, including lookups.
  A section uses at most 24,000 tokens. An explicit section retry has a new
  allowance; it does not rewrite other sections. A larger configured allowance
  can cost more. Requests time out after five minutes.
  Chat, summaries and Insights interpretation keep their existing limits.

Monthly reflections require a model endpoint that accepts strict JSON Schema
responses alongside tool calls. Ragabond sends the report's schema with each request;
on OpenRouter it also requires routing to endpoints that support the requested
parameters. Enforcement varies by provider. Ragabond still checks the returned
report, including its citations, before saving it. A refused request is reported
without retrying or falling back to an unconstrained request.

Bondito is off unless the table is present and the key is set. A key in your
environment does not turn it on by itself. Once the table is there, the
dashboard's **settings** page can switch Bondito off and on, change the model
and the one that writes your months (choosing from the models the service
lists; leave the second empty to use the first) and replace the key.

**What is sent.** When Bondito looks something up, the chat text and memories it
reads are sent to that service, with recognizable credentials masked like any
other output. Choose a service you trust with your history. Writing a month sends
its measured facts, chat titles and first prompts, a bounded sample of its
messages and what up to ten lookups read. Each question, and each month
written, makes a few requests, which that service bills to your key; a failed
request is never retried. A month the page starts writing by itself may be
written once more when Bondito's reply is not a reflection at all; see
[Insights](insights.md).

### Register Bondito tool sets

Register tool definitions once for agents that ask Bondito about your history.
On a computer managed by `mash services start`, add a named set to the
node's existing `[assistant]` configuration and run `mash services start`
again.

```toml
[[assistant.tool_sets.releases]]
name = "release_status"
description = "Read the release manifest for a repository and tag."
input_schema = { type = "object", required = ["repo", "tag"], additionalProperties = false, properties = { repo = { type = "string" }, tag = { type = "string" } } }
```

Add another `[[assistant.tool_sets.releases]]` entry for another tool in
the same set. A group can register up to 32 sets with up to six tools in each.
On a server you configure directly, use
`[[assistant.groups.personal.tool_sets.releases]]` in `server.toml`, replacing
`personal` with the authorized group, then restart the service. Remove a set
from the configuration and restart to unregister it.

Registration describes the tool. Install and authorize the actual lookup in
the calling agent's environment, then name the set in
[`ask_mashy`](mcp.md#give-bondito-a-tool-the-caller-can-run). Definitions contain
names, descriptions and schemas. Keep credentials with the caller.

## Friction decisions

[Your month](insights.md#priorities-habits-friction-and-repeats) counts
friction, the prompts where you pushed back on or corrected an agent, only
with a decision service. It is off unless you add this table:

```toml
[decisions]
service = "typesafe"
model = "jev-latest"
token_env = "TYPESAFE_API_KEY"
```

- `service` is the decision service: `typesafe`, which answers at
  `https://api.typesafe.ai`.
- `model` is the decision model's name as that service knows it.
- `token_env` names the variable that holds the API key. For a service on
  your computer, set it before running `mash services start`, or keep the
  key in `~/.mash/node.env`, one `NAME=key` line, readable only by you. A
  variable that is set wins.
- `max_prompts_per_month` (optional, default 6000, at most 12000) bounds how
  many such prompts a month may hold, whether or not they were judged
  before. A month with more sends nothing and is written without friction
  counts; scores it already has are kept in case you raise the bound.

For a shared service, add the same settings under
`[assistant.groups.<group>.decisions]` in the server configuration and set
the key on the server. With Compose, put the key in the private `.env` file
as `MASH_DECISIONS_KEY` and name that variable in `token_env`.

The table enables friction scoring when Bondito writes a month with your
configured model service. A month with an existing reflection sends prompts
for scoring only when you explicitly ask Bondito to rewrite a section.

**What is sent.** For each prompt you typed in a chat you began, except a
chat's first prompt and prompts an app composed for you, Ragabond sends its first
600 characters and the last 300 characters of the agent's message before it,
with recognizable credentials masked, and nothing else. A month of about
5000 such prompts is about 3 million input tokens, which the service bills to
your key.

**When it is sent.** Each prompt is sent once. Its score is kept with the
month, and when Bondito writes the month again, as it does for the current
month whenever you ask after new chats, Ragabond sends only the prompts that
have no kept score: new ones, and ones whose own text or the end of the
agent's message before them now reads differently. A month with nothing new
sends nothing. Scores for prompts that are no longer in the month are dropped
then, and forgetting a chat removes its scores at once. Changing `model`
judges every prompt again, as does a Ragabond release that changes the question
the service is asked.

Up to four requests run at once. A failed request stops the writing and
the status explains the reason, such as a rejected key (401), no credit
left (402) or too many requests (429). Ragabond keeps the scores it received
before the failure. An explicit retry sends only the remaining prompts.
Remove the table to write months without friction counts.

## Insights' home time zone

[Your month](insights.md#your-month) counts months, days and hours in one home
time zone, so every device that opens the dashboard sees the same months. It
is the zone of the machine running the dashboard, or UTC when Ragabond cannot tell
that zone. To choose another, pick it under **Settings › Insights**, or set an
IANA time zone name:

```toml
[analytics]
time_zone = "Europe/Berlin"
```

Ragabond refuses a name its time zone database does not know, such as
`Berlin` or `+01:00`. Remove the line to go back to the machine's zone.
`mash status` reports the zone in use as `configuration.home_time_zone`.

## Usage log

The [usage log](privacy.md#the-usage-log) on this computer keeps each call for
90 days. To keep calls for another period, from 1 to 3650 days:

```toml
[usage]
retention_days = 30
```

Ragabond deletes older calls as it records new ones, a few hundred at a time, so
a shorter period takes effect over the next calls rather than at once.
`mash usage clear` deletes everything at any time.

Ragabond delivers diagnostics for eligible new calls to the configured Ragabond
server, including after an upgrade. To keep client diagnostics local:

```toml
[usage]
upload_diagnostics = false
```

The service's own log of answered reads is configured on the server.

## GPU embedding on Windows

Native Windows indexing prefers Windows ML with TensorRT RTX when the provider
is ready. On x64 Windows 11 24H2 or later with a supported NVIDIA GPU and driver,
run `mash models install` to prepare the provider through Microsoft's Windows ML
catalog. Ragabond falls back to DirectML on a compatible DirectX 12 GPU and to the
CPU if GPU acceleration is unavailable.

Compose and WSL 2 services run in Linux and use their configured CPU or
remote-worker engine. To keep native Windows embedding on the CPU, configure
the process doing inference.

```toml
[embeddings]
backend = "local"
accelerated = false
```

- Run `mash models install` once after upgrading, so the model the GPU runs is
  present; it adds about 90 MB to the download on Windows. Until then Ragabond
  embeds on the CPU and says so.
- When the embedding engine cannot use a GPU, it chooses CPU before model
  work starts and reports its fallback reason. `accelerated = false` skips
  that GPU attempt.
- In one DirectML test on a Tesla T4, indexing embedded about 90 messages
  a second, where the same machine's four CPU cores managed about 17. A weak
  integrated GPU may be slower than your CPU; if indexing got slower, turn it
  off.
- DirectML needs the card's ordinary display driver. A data-center card left
  in compute-only mode by its driver is not visible to it; the CPU is used.
- Search-query embeddings stay on the CPU.
- The setting does nothing on other systems.

## GPU reranking

The native Windows reranking worker uses the same Windows ML and DirectML
providers as [GPU embedding](#gpu-embedding-on-windows). To use the CPU on
Windows, set `accelerated = false` under `[reranking]` with `backend = "local"`.
On Apple silicon, the CPU is the default and you can opt in to experimental
Core ML reranking.

```toml
[reranking]
backend = "local"
accelerated = true
```

- The first search that reranks starts a background worker and uses the CPU
  meanwhile. Later searches use the ready worker.
- The worker leaves by itself after 15 minutes without a search and starts
  again when one needs it, which takes a few seconds.
- On a Mac, the first start ever compiles the model, which takes a minute or
  two and keeps about 2 GB beside the models. While running, the worker holds
  about 1 GB of memory.
- `mash search --diagnostics` reports `reranker_engine` as `remote` when the
  worker answered and `cpu` while it is not up.
- If the GPU cannot be used, searches stay on the CPU and Ragabond tries again
  after an hour. The worker's messages are in `reranking-worker.log` in the
  models directory.
- The setting does nothing on Linux.

## Remote reranking

To score candidates on an authenticated Ragabond reranking worker elsewhere, add:

```toml
[reranking]
backend = "remote"
url = "https://reranking-worker.example/rerank"
token_env = "MASH_RERANKING_TOKEN"
timeout_milliseconds = 1500
```

This sends the query and the excerpts being ranked to the worker. The optional
Modal deployment is documented in `deployment/reranking/README.md`; it needs no
local CUDA installation. Set the token variable to the Modal proxy token's ID
and secret joined by a period, and use its emitted endpoint URL.

Alternatively, start Ragabond's own worker with
`mash-server --reranking-worker 127.0.0.1:8000`: it uses Core ML on Apple Silicon,
Windows ML or DirectML on a supported Windows GPU, and CPU elsewhere. The standalone
worker is experimental. See
`deployment/reranking/README.md` in the source repository. A worker on the
same machine uses a loopback address such as
`url = "http://127.0.0.1:8000/rerank"`, with the port you started it on. To reach
the worker from another machine, put its loopback listener behind HTTPS.

- Set the variable named by `token_env` in every process that searches: MCP
  servers, the dashboard and your shell, and use that same bearer token for the
  worker.
- `timeout_milliseconds` accepts 100 to 10000. A cold worker takes much longer
  than that.
- Keep `mash models install` in place. When the worker does not answer in time
  or the token is missing, that search reranks on your CPU. Failed requests are
  never retried.
- `mash search --diagnostics` reports `reranker_engine` as `remote`, `cpu` or
  `cpu-fallback`, with a `reranker_fallback` reason:

  | Reason | What happened |
  | --- | --- |
  | `timeout` | No reply within `timeout_milliseconds`, typically a worker still starting. |
  | `unavailable` | The connection failed or the worker returned an error. |
  | `credential-missing` | The `token_env` variable is not set in the searching process. |
  | `recipe-mismatch` | The worker's reranking model differs from the installed one. |
  | `invalid-response` | The reply did not match the request. |
  | `input-limit` | The query or candidates exceed the worker's request limits. |

  A worker that is not running reports `unavailable` on Linux. On
  Windows it reports `timeout`, and each search waits that long first.
- When searching by meaning is your default (`intent = "related-discussion"`
  with reranking), MCP and dashboard start, and the agent plugin's
  session-start refresh, send a text-free warm-up request to the worker. With
  word search as the default the worker is left alone until a search by
  meaning needs it. Set `MASH_RERANK_WARMUP=off` to disable warm-ups.

## Memory capture

With the current agent plugin, new outcomes are captured automatically. To
disable capture and explicit backfill:

```toml
[records]
enabled = false
```

Recall of existing memory remains available. The optional `backfill_since` is a
setup-time cutoff in Unix milliseconds; it does not schedule work. Historical
chats are reviewed only during an explicitly requested
[memory backfill](records.md#backfill-earlier-memory).

<span id="local-qdrant"></span>

## Service storage and search

The service's strict TOML configuration names the environment variables for
its PostgreSQL writer connection, restricted analytical reader connection,
Qdrant HTTP/gRPC endpoints and Qdrant API key. Both Qdrant endpoints must
reach the same instance. Clients hold only their Ragabond service credential.

The Compose stack supplies these settings and persistent volumes. Change
the service's search recipe in `server.toml`, then explicitly activate it
and replay retained history when required.
[Compose configuration and maintenance](../deployment/compose/README.md)

## Share across your machines

Use the `[server]` connection shown above on every machine. Give each one
its own node ID and token, with the same group ID and service URL.
[Connect multiple machines](shared-index.md)

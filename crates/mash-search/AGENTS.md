# Search index and inference

Read the root guide first. Review the [history database guide](../mash-history/AGENTS.md) for publication and history revision changes.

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

- The service owns the Qdrant engine and collection schema for lexical/vector
  search. Clients retain ingestion checkpoints and bounded pending uploads.

- Search covers dialogue only. Tool calls and their outputs remain in the history
  database for viewing, export and analytics. Do not add tool-output search.
  Typed references (#342) may take exact identifiers (a commit SHA, a PR or issue URL) from tool output; tool output text is never searched or stored for search.

- History-schema changes must not automatically invalidate Qdrant. Preserve valid search
  data; use targeted payload, filter-index and supported settings updates.
  Recompute vectors only when their model or relevant input changes. Keep
  freshness checks truthful and search replayable from PostgreSQL. Start without a
  separate Qdrant migration framework; replacement collections serving alongside
  old collections are a possible later design, not a requirement.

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

- Never download models outside the explicit `models install` command.

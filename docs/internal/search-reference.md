# Search reference

[Documentation](../README.md) · [Project home](../../README.md)

Search evidence includes `lookup.view` and `lookup.list_attachments`: copy these
argument objects into the corresponding MCP tool. They preserve the owning
machine identity for service reads. Both
compact and extended results keep them.

`list_chats` rows carry the same `lookup.view` object for the chat's first
message (by display position); it is absent only for a chat with no retained
messages. `view` accepts message IDs only. Chat IDs and message IDs are separate
namespaces, so `view` never reinterprets an ID: an ID that matches no message is
a `not-found` error (exit 13), and when it is a chat ID the message names
that chat's first message ID.

For scoped history questions, use MCP `status` with an optional `coverage`
object containing `provider`, `node`, `after`, and `before`, or run
`mash status --coverage --provider claude-code --node xenia`.
Coverage time selectors use message timestamps in Unix seconds; observed bounds
are Unix milliseconds. The report separates recorded provider scan state from
scoped retained-row counts. Coverage describes retained scan evidence and matching canonical rows.
An incomplete, rejected or obsolete scan cannot establish complete provider
history. Inspect the reported bounds and interpretation version alongside
search readiness.

`exact-mention` intent, the default, takes a query of several unquoted terms as
words: each (or an accepted prefix or typo alternative) is required in one
message, ranked by BM25, then recency. It loads no models, needs no dense
views, and ranks the selected machines' retained dialogue. A single term or
a query wrapped in double quotes is instead verified as one literal, so
identifiers such as `voyage-code-4` are not split. Ranking and vector overrides are rejected for both. The service applies the same literal validation to its candidates.

Live search (`mash search --live`, dashboard typing and Raycast) uses
`Operation::LiveSearch`. It selects the authenticated machine's retained
history through `/v1/search/typing`, takes the word path, loads no model and
returns at most 20 chats. The typed server route uses the common Qdrant
`search_typing` path and bounded candidates.

The dashboard debounces input before making a request. Submitted search uses
the full request and ranking budgets. Historical measurements from
2026-11-22 compared the retired direct-local typing path with literal search
on an 837k-message corpus. Those timings do not characterize service HTTP
latency.

Semantic (related-discussion) search supports English queries. Exact-mention
search does not use this model-language check. Unsupported scripts and confidently
detected non-English queries return a usage error asking for an English query,
before loading models or opening an index. Short names and ambiguous technical
terms remain searchable; language detection cannot reliably classify every short
or mixed-language query.

`--sort recent` (MCP `"sort":"recent"`) orders the results that qualify newest
first, after relevance has chosen them; a chat sorts by its latest matching
message, and undated results come last. With paging, relevance chooses each
page and recency orders only that page, so pages never repeat or skip results. The default, `relevance`, keeps the
relevance order. Exact-mention search already breaks ties by recency.

CLI search accepts repeatable `--provider`, `--node`, `--role`, `--chat`,
`--project` and `--repository`. Repeated values for one field are alternatives;
different fields are combined with AND. `--node` filters publishing identity and
does not connect directly to another node. A loopback installation uses its configured machine identity. `--days` is a rolling message-age window. `--after` is
inclusive and `--before` exclusive; both accept `YYYY-MM-DD` (UTC midnight) or
RFC3339 timestamps with an explicit offset.

MCP exposes the same selection fields: `provider`, `chat`, `node`,
`role`, `project` and `repository` are arrays, including for a single
value.
`after` and `before` use Unix seconds. Omitted or empty shortcut arrays impose
no restriction; an empty list inside a structured predicate, such as
`{"chat": []}`, matches nothing. Unknown chat IDs match nothing.
Use canonical `chat_id` values returned by chat search to drill down
into messages from promising chats:

```bash
mash search 'deployment' --unit chats
mash search 'rollback procedure' --unit messages \
  --chat CHAT_A --chat CHAT_B \
  --provider codex --provider claude-code
```

The corresponding MCP drill-down request is:

```json
{
  "query": "rollback procedure",
  "unit": "messages",
  "chat": ["CHAT_A", "CHAT_B"],
  "provider": ["codex", "claude-code"]
}
```

```bash
mash search 'database migration' --provider codex --provider claude-code \
  --role user --role assistant --after 2026-09-01 --before 2026-10-01
mash search 'deployment' --repository https://github.com/mashhq/mash.git \
  --node dev-macbook --node xenia
```

For Boolean combinations, use `--filter` with a structured JSON expression, or
the MCP search tool's `filter` argument. This is a query expression; configuration
files remain TOML.

The MCP search tool accepts `filter`, `fusion`, `ranking` and
`vector_search`, but its published schema does not list them. They are
tuning for the person running Mash: listing them cost every agent's model
about 4,600 characters per session, small models misused them, and `filter`'s
self-referencing schema is refused by some model services. Pass them by name
when you need them. Each expression contains exactly one operator:

- `all`: AND of expressions; an empty list matches everything.
- `any`: OR of expressions; an empty list matches nothing.
- `not`: negation of one expression.
- `node`, `provider`, `role`, `chat`, `project`, `repository`: lists of exact, case-sensitive values.
- `after`, `before`: inclusive/exclusive Unix timestamps **in seconds**.

An MCP request can select either repository while excluding tool messages:

```json
{
  "query": "database migration",
  "filter": {
    "all": [
      {"provider": ["codex", "claude-code"]},
      {"any": [
        {"repository": ["https://github.com/mashhq/mash.git"]},
        {"project": ["/home/james/scratch/mash"]}
      ]},
      {"not": {"role": ["tool"]}}
    ]
  }
}
```

The CLI accepts the same expression through `--filter '...JSON...'`. Convenience
flags and the structured expression are combined with AND. Filters apply before
lexical/semantic candidate limits in service Qdrant, then results are reranked. Raw SQL, regular expressions, and glob patterns
are not supported. Limits are eight levels of nesting, 128 expressions, and 100
values per field list.

Project means the chat's first recorded working directory. Repository means
the chat's logged Git repository URL, or the locally available Git origin for
that directory at ingestion time. They are chat metadata; the first
directory applies to the whole chat. Unavailable metadata remains unknown,
so a positive filter does not match it and a negated filter does. Date filters do
not match messages without timestamps. Incompatible schemas are rejected untouched; follow the
[upgrade guide](../upgrades.md) to preserve retained history.

Chat results fold copies. A message copied into forked chats (same provider,
role, text and message time) earns one chat result; the chat with the smallest
ID stands for the forks so lexical and semantic candidates fuse, and the other
copies are listed under the match's `copies`. A fork still appears by itself
for messages only it holds. Message results keep every canonical message.

## Tune semantic ranking

Optional `[views.query]` settings select the default `unit` (`"chats"` or
`"messages"`) and `limit` (1–200). Omitting them preserves chats and 20 results.
CLI/MCP search parameters override either setting without rebuilding the index.
`[views.query.fusion]` controls hybrid candidate fusion independently of views
builds: `rank_constant` defaults to 60 (1–1000), and `lexical_weight` and
`semantic_weight` each default to 1 (1–100). Higher weights favor that candidate
stream before contextual reranking. `recency_weight` (default 50, 0–100) favours
newer messages in the final order: recency is ranked like another candidate
stream and combined with the relevance order, at that percentage of
relevance's weight, after reranking and before paging. A newer
message can overtake comparably relevant older ones, but a strong old match
still outranks a weak new one; undated messages get no recency credit and 0
ranks by relevance alone. These query-only settings take effect on the next request, and require no
index rebuild. Exact-mention search is independent of fusion settings.
Set `[views.query] ranking = "fusion"` to keep fused hybrid ordering and skip
contextual reranking and its context fetches. The default is
`"contextual-rerank"`. This query policy uses the same typed CLI/MCP core for all machine selections.
It changes no stored vectors or canonical history. Dense query embeddings still require
the installed local embedding model. Fusion skips loading the reranker;
local installation inventory validation remains required. Status reports `query_models` as
`"available"` or `"unavailable"` for current TOML query defaults,
separately from physical `models_installed`. Switching ranking reloads the
matching cached backend.
Use diagnostics to compare execution and results before choosing a default.
For one search, use `--ranking fusion` or MCP `"ranking":"fusion"`; the other
choice is `contextual-rerank`. Omission inherits current TOML. Explicit ranking
overrides require related-discussion intent, do not persist, and never rebuild
the index.
For one hybrid request, CLI `search` accepts `--fusion-rank-constant`,
`--lexical-weight`, `--semantic-weight` and `--recency-weight`; MCP `search` accepts a partial
`fusion` object with the corresponding underscore-named fields. Omitted fields
inherit current TOML defaults. Overrides are validated before model work,
apply to the selected service results, and are rejected for exact-mention.
For resolved policy and retrieval outcomes, use CLI `search --diagnostics` or
MCP `search` with `"diagnostics":true`. The optional report includes selected
artifacts, completed retrieval sources, fallback, result count and core time.
It does not run indexing or change search results.
See [canonical enrichment and views configuration](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/docs/silver-gold-configuration.md)
for the layer contract and current configuration scope.

## Qdrant views groups and their owners

Each configured service group owns two collections,
`mash_views_<blake3(group)>_messages` and
`mash_views_<blake3(group)>_state`. Group identity is independent of any client
filesystem path.

The state collection records ownership, selected settings and machine view
certificates. Service administration controls machine retirement.
Replay repairs derived data from PostgreSQL while preserving canonical
ownership and revision guards. Keep cleanup scoped to explicitly owned groups.

## Per-query vector retrieval

For a single related-discussion search, use `--vector-search exact`, or
`--vector-search hnsw --hnsw-ef 80`. MCP accepts
`vector_search: {"algorithm":"hnsw","ef_runtime":80}`.
Omitted settings inherit the persisted group default. These overrides affect
retrieval from compatible dense views and leave stored vectors unchanged.

An HNSW search whose filter keeps named chats (`--chat`, or a `chat` term
anywhere but under `not`) also asks Qdrant for ACORN, at its default
`max_selectivity` of 0.4; every other filter searches the plain filterable
graph. Qdrant adds graph edges per payload value but never for a set of chat
IDs, so a few chats' messages can sit where a filtered search does not reach.
Measured on a copy of a real 128k-message index with 200 real queries
(mash-urwd, December 2026), recall@10 against `exact` search, and median
latency in Qdrant:

| Filter (share of messages kept) | HNSW ef 200 | With ACORN |
| --- | --- | --- |
| None, or the main machine (100%, 99.5%) | 0.988–0.989, 5–7 ms | unchanged (above 0.4) |
| A second machine (0.5%) | 0.967, 2 ms | 0.969, 17 ms |
| One project (30%, 4%, 2%, 0.1%) | 0.988, 1.0, 0.997, 1.0; 1–7 ms | 0.994, 1.0, 1.0, 1.0; 6–44 ms |
| 7 or 30 days (3.5%, 20%) | 1.0, 0.998; 3–7 ms | 1.0, 0.998; 26–33 ms |
| Machine + project (4%), machine + 7 days, project + 30 days (6%) | 0.997–1.0, 2–4 ms | 1.0, 26–37 ms |
| Role `user` (16%) | 0.992, 3 ms | 0.994, 26 ms |
| One chat (median 6 messages; large chats 561) | 0.999, 0.996; 0.4–3 ms | 1.0, 0.996; 0.4–24 ms |
| Five chats (0.2%) | 0.82, 1.6 ms | 0.995, 8 ms |
| Fifty chats (3%) | 0.970–0.975, 6–13 ms | 0.995–0.998, 35–45 ms |

For the other filters ACORN gains under a point at five to ten times the
latency, so it stays off for them. `exact` scored every filter at recall 1.0,
and in 0.3–1.6 ms for filters keeping under 5% of messages, because Qdrant then
scores only the points the payload index returns; the collection's 10 KiB
`full_scan_threshold` keeps Qdrant's planner from taking that path by itself
(mash-lx9m weighs choosing it for narrow filters). Scripts and the
full table are in `mash-artifacts/research/qdrant-acorn/`.

## Chapters

A long chat's chapters are the places it moved on (mashhq/mash#328). The
service finds them on read, for `POST /v1/chapters`, the dashboard's
`/api/chapters` and `view` (CLI and MCP), with no model and nothing embedded.

**Where they are computed, and why there.** Turns are derived in PostgreSQL
after every canonical write; message vectors live in Qdrant and arrive after
that commit, when the views are materialized. A derivation stored beside the
turns would be stale until the vectors arrive and would need its own
migration and invalidation. Instead `Store::chapters`
(`crates/mash-history/src/store/chapters.rs`) reads the chat's
fingerprint and messages from one read-only snapshot
(`history/chapters.rs`), checks that the node's views were built with this
group's build and model generation and that the chat's projection evidence
names exactly that fingerprint and is complete, and then reads the stored
`vector` payloads of the chat's dialogue messages by point ID
(`views/qdrant/stored_vectors.rs`), keeping only vectors of the current
generation. The pure rules are in `crates/mash-history/src/chapters/`.

**Cache.** Results stay in process memory for 256 chats, keyed by group,
machine and chat and stamped with the chat's fingerprint (which changes with
any of its messages), the model generation and whether its vectors were
current. A stamp that differs is recomputed, so an answer is never stale; when
a chat's vectors arrive, its stamp changes. Nothing is persisted, so there is
no migration, and `forget` drops the chat's entry along with its history.

**Without vectors.** When the views are behind the chat, built with another
model, unreadable or hold no vector for it, `basis` is `pauses`, the answer
carries a `notice`, and only long pauses divide the chat. A long agent run
then has no chapters.

**Rules** (tuned on two judges' blind labels; held-out precision 1.00, recall
0.50, so the UI presents them as places the conversation moved on, not a
table of contents):

- Units are the person's turns. A turn whose first message is not a request
  the person typed (a notification, another session's message, a turn the
  assistant started) folds into the turn before and does not extend its
  activity. A message without a turn (tool traffic, compaction markers) joins
  its parent's turn, or with no parent in the chat the turn of the message
  before it. An assistant-started turn is not treated as a rewind.
- Chats under 12 turns get none. A chat of at most 2 turns with at least 20
  agent dialogue messages is divided by those messages instead.
- A pause of 4 hours or more, from the end of the person's own turn to the next
  request, starts a chapter; longest pauses first.
- Turn vector: the normalized mean of the request vectors and of the agent's
  vectors, weighted 1:1. Similarity across each gap compares the mean of two
  turns on either side; a gap whose similarity is at most −0.5 standard
  deviations from the chat's own mean is a candidate, ranked by its depth below
  the neighbouring peaks (as a z-score), deepest first, equal depths latest
  first. A spread under 1e-9 counts as none, so identical vectors make no dips.
- A turn of confirmations alone ("yes", "go ahead", `/loop 5m keep going`, an
  option picked from a list, fewer than four words not counting pasted IDs)
  never starts a chapter by a dip; a pause may.
- At least 2 turns per chapter; at most min(20, turns ÷ 4) chapters.
- Long runs: windows of 5 messages, z ≤ −1.0, at least 5 messages per
  chapter, at most min(10, messages ÷ 15), no pauses.
- Compaction, files touched and calendar-day changes were measured and add
  nothing; they are not used.

**Openings and titles.** A chapter carries `opening`: its first substantive
request, masked whole by the service's response policy (and again by the
client's output masking) before it is cut at a word to about 70 characters.
It is a quote of what the person typed, never presented as a name. Long-run
chapters have no opening.

**Summaries and titles.** `title`, `description` and the chat's `summary` are
written by the service's annotator when an annotation run covers the chat
(`crates/mash-server/src/annotations/run/chat.rs`): only for a chat whose
every chapter got a note, from those notes, through `keep_annotated_names`.
Summarize in the dashboard is that run for one chat, started from the
annotation estimate like any other. The text is checked (`check_names`:
titles 3–60 characters, descriptions 10–160, the summary 40–900, one line of
plain text; one per chapter, no repeated title). The service still accepts
`POST /v1/chapters/names`, which older dashboards sent with
names Mashy wrote from chapter excerpts: it recomputes the chapters, refuses
(409) names whose boundaries are not the current ones, checks the text again,
and replaces the chat's rows in `mash.chapter_names` (one per chapter, keyed by
its first message with its last ordinal and size) and `mash.chapter_summaries`
(with a digest of every chapter's boundaries) under the machine's write lock,
only if the chat's fingerprint is still the one the chapters were found from.
Reads attach a name to the chapter with the same boundaries and the summary
only while the digest matches, masked under the response policy. The rows
refer to the machine rather than the chat row, which every write of the chat
replaces; `forget`, and reconciliation removing a chat's last source, delete
them. They are not exported: they are a cache of the chat's own dialogue.

**Usage log.** Reading chapters is not logged separately: the chat page and
`view` that show them already are.

**Search hits.** A hit may carry `chapter` (`MatchChapter`: `number` of
`count`, the chapter's first `message_id`, `started_at` and Mashy's `title`),
on `SearchHit` in the service protocol and on each `ChatMatch` and message
result. Search never finds chapters: hydration
(`store/search.rs`, `store/match_chapters.rs`) looks each hit's chat up in
the chapter cache with exactly the stamp a chapters read would use (the
chat's fingerprint from the same `search_facts` snapshot, the model
generation, and whether the node's views hold the chat's current vectors) and
places the hit by its `ordinal` (read with the facts) in the chapter whose
ordinal range holds it. A chat with fewer than two chapters is left without.
So a hit shows its chapter only when the chat page, `view` or Summarize read
its chapters recently and nothing about the chat has changed since; a miss
costs one cache lookup per chat and no query. Only when some chat hit the
cache is `mash.chapter_names` read, once per machine for those chats
(`chapter_names_of`), and a title is attached only to the chapter with the
same boundaries, masked under the response policy and again by the client's
output masking. The field is optional and lenient on every side: an older
service sends none, an older client ignores it, and the dashboard shows
nothing when it is absent or incomplete. The dashboard shows it as one muted
line under the passage ("Dec 9, 14:20 · chapter 3 of 8", or the title in
place of the time); compact CLI/MCP output passes the object through, and MCP
text adds one `Chapter N of M` line.

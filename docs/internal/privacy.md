# Privacy and stored history

[Documentation](../README.md) · [Project home](../../README.md)

## Data boundaries

Native history remains in provider-owned files. The client reads those files,
applies ingestion privacy policy and keeps a private durable delivery queue.
The configured Mash service retains canonical history in PostgreSQL and
searchable dialogue in Qdrant.

A loopback Compose deployment keeps these processes on the same computer.
A private remote deployment uploads history to that host. Database credentials
stay on the service. Machine bearer tokens authorize access to one group and
writes owned by that machine.

Embedding inference runs where configured. Service view generation uses its
local assets or an explicit authenticated worker. Query embedding and local
reranking stay on the client machine. The optional dashboard assistant receives
bounded evidence only when enabled with its configured model service.

The dashboard's default listener is loopback. Portable backups preserve
sensitive canonical history. Output masking leaves those backups sensitive.

## Remove a chat from Mash

```sh
mash forget CHAT_ID
```

The service commits the owned chat's removal and tombstone in PostgreSQL before
refreshing search. Later ingestion respects the tombstone. Other machines'
independent copies, provider files and older backups retain their own lifecycle.
Inspect the operation result and readiness after a failed search refresh.

## Private spans and credential policy

Closed `<private>…</private>` spans are replaced during normalization in
message text, search projections, tool inputs and titles. An unclosed tag
masks nothing. Native provider files stay untouched.

The node's `[redaction]` settings control ordinary output and uploaded
canonical text through `output` and `publication`. A changed publication
policy forces source recapture on the next scan. The server independently
controls response masking. Retained UTF-8 attachments are credential-masked
when captured.

Credential detection is best effort. Arbitrary or obfuscated secrets may remain.
Search excerpts preserve source offsets while masking recognizable credentials.
Text that is one JSON object or array, such as a Codex tool item stored as a
message, is searched as serialized text and in each decoded string value, and
masked only inside its string values: it stays valid JSON with the same keys,
so the item's type and tool still read back. Interpretation version 8 re-reads
sources so that items masked by earlier versions, whose JSON masking could
break, are stored whole again.
Trace events and database failures omit canonical bodies, SQL parameters and
credentials.

## Analytical access

Direct analytical SQL uses the restricted `mash_analytics_reader` login and
security-barrier logical views. Protected transaction context determines the
authorized group, machines, date scope and masked fields. Read-only SQL and
bounded execution/output checks supplement the database privilege boundary.

The service's usage log (`mash.usage_events`, schema 27) is read through the
`usage` and `usage_results` views under the same scope, by the machine that
asked. The `memory_reads` and `memory_misses` views (schema 30) read the same
log without its query text or parameters, scoped on both the machine that
asked and the machine that holds the record. It is not canonical history: it
is not exported, replayed or searched. See [the usage log](shared-api.md#usage-log).

Canonical numerical datasets use the same scoped source identities and
revisions. Python rendering and analysis receive only the bounded selected
dataset. Provider files and ingestion checkpoints remain outside the analytical
contract.

The [user privacy guide](../privacy.md) describes the operational choices.

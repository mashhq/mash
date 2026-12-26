# Mash protocol checks

Small TLA+ state machines describe persistence boundaries that are difficult
to exercise through examples alone. TLC explores every reachable state in each
configured finite model, checking safety and, where stated, progress after
failures stop. These are manually maintained abstractions, not generated Rust
specifications or proofs of the backing services.

`NativeRollout` specifies the pending native deployment controller's rollback
boundary. **Passing this model does not certify the deployment controller or
the backing services.** The server's `deployment.rs` gate
holds HTTP admission, annotations, usage workers and roster updates until its
matching private receipt says `active`. It requires a
completed candidate preflight/rehearsal, watcher-first stop, a drained old
service, a cold snapshot, candidate validation with external work held, and
durable promotion before accepting work. A lost promotion reply keeps the
durable decision: it cannot authorize rollback. A failed candidate must stop
before restoring the snapshot and starting the old executable.

Native staging in `mash-host/src/native/deployment/admission.rs` holds the
start and owner locks, requires recorded stopped children, and refuses an
unresolved earlier receipt. `owner.rs` binds the gate again after taking its
lifetime lock, so a launch plan built before staging cannot bypass it.
The production owner takes that lock before reading settings or writing any
startup configuration. `deployment/stopped.rs` holds the start, deployment and
owner locks together and validates the stopped state; filesystem restoration
must preserve those lock-file inodes rather than replacing them with backup
copies.
`deployment/activation.rs` validates the candidate through its authenticated
freshness route and durably promotes the receipt under a deployment lock.
Inspection recovers the decision without a new probe, including after a lost
promotion reply. `deployment/backup.rs` takes the stopped guard and writes a
private verified cold copy through `mash-model/src/platform/snapshot.rs`, with
live lock files excluded and a ready receipt only after verification.
`deployment/restore.rs` requires the stopped guard, matching pending candidate
and verified backup, persists a startup blocker, and restores through the
snapshot helper without replacing lock inodes. Successful restoration leaves
the blocker in place until the previous executables can be verified. Startup
refuses even a malformed blocker. Finalization verifies the retained executable
pair and launch pointer, and the unchanged restored service inventory under the
same lifecycle locks before durably removing the blocker. Partial-restore
recovery still requires inspection. `deployment/native/rollout.py`, invoked by
the canonical Ansible playbook, now orders these hooks and resolves admission
before rollback. Its stand-in acceptance tests cover ordering and lost replies;
`just native-check` exercises database-change rollback and HTTP admission with
real PostgreSQL, Qdrant and Mash, using only supervisor-command stand-ins.
Completed checkpoint and backup failures recover the unchanged old service
before candidate staging. Those paths do not change the model's candidate,
snapshot or promotion transitions; their restart conditions are checked by
controller failure-injection tests. Interrupted or uncertain commands do not
take those recovery paths.

The implementation boundaries being reviewed are `mash-server/src/serve.rs`
(startup, background annotation and usage recording), `mash-server/src/lib.rs`
(HTTP admission), `mash-host/src/native/owner.rs` (child shutdown), and
`mash-host/src/native/deployment.rs` (preflight, checkpoint and clone rehearsal),
all under `crates/`. The fleet controller binds these into one rollout.
Ordinary reads can have usage-log side effects; holding only ingestion
is insufficient. Paid background work must also wait for promotion.

The finite model has two acknowledged writes and one deployment attempt. A
snapshot abstracts the entire stopped service state, including PostgreSQL,
Qdrant and configuration, not just an earlier online database dump. Acknowledged
writes must survive rollback; restoration must never run beside live children;
the old binary requires the old schema; and a committed rollout cannot be
restored. Four negative configurations demonstrate early snapshots, early
candidate work, restoration under a live process, and forgetting an unacknowledged
promotion. The model assumes atomic durable promotion and complete, validated
snapshot restoration. Filesystem failures, partial restore recovery, disk space,
process identity, probe authentication and the real one-minute health deadline
need implementation tests; the model checks neither timing nor liveness.

`AnalyticsAuthorization` checks PostgreSQL analytical reader sessions, including
transaction identity, deadlines, cancellation and delayed cleanup. Its source
mapping, assumptions and expected counterexamples are documented in
[Analytical authorization](analytics-authorization.md).

`ArchiveImport` checks atomic portable-history import, digest-bound retries and
the race with a machine's first ingestion. Its source mapping and bounds are in
[Archive import](archive-import.md).

`RuntimeMigration` checks native PostgreSQL writer compatibility across the
schema-17 to schema-18 transition and the schema-18 to schema-19 view
update. Both drain admitted writes before publishing the new statement guard.
The first creates the projection, while the second retains the projection
maintained by existing writers. The schema-19 to schema-20 index migration
repeats the second shape and shares its configuration, as do the schema-20
to schema-21 change of tool-duration vocabulary and the schema-21 to schema-22
addition of each tool row's endpoint times, which that migration fills for
stored rows inside its own transaction. Retained old connections and earlier
transactions that have yet to acquire admission must fail later guarded
writes. Its source mappings, bounded assumptions and deliberate counterexamples
are documented in
[Runtime migration](runtime-migration.md).

`NativeTransactionRetry` checks the bounded ingestion retry after a confirmed
PostgreSQL deadlock and a successful outer rollback. It preserves the upload
identity, rechecks committed receipts and excludes admission, rollback and
COMMIT errors from automatic retry. Its source mapping and deliberate
counterexamples are in [Native transaction retry](native-transaction-retry.md).

## Run

`ProjectLookup` checks a chat write racing an alias change on another machine.
`Stage` represents uncommitted canonical writes under the existing machine
and record locks; `Refresh` maps to `history/projects/lookup.rs`, taking the group's
transaction advisory lock before reading current committed places and aliases.
Alias mutations also acquire it before touching an alias row. Ingestion adds
only missing raw values; an alias change refreshes all retained values, which
is the full-map operation abstracted by this model.
`Commit` publishes history and lookup together; cancellation rolls both back.
The model assumes PostgreSQL READ COMMITTED and the existing lock order
(machine, then records, then the group). Refresh acquires no further machine
or record locks. A source commit deletes its staging before it writes the
chat, so the group lock its chat write ends with is held only for that
commit's last statements; that reorders statements inside one transaction
and adds no modeled step. The bounded model has two
writers and two raw values; it checks lookup equality after either writer
commits or aborts, not throughput, SQL privileges or normalization itself.
Its three negative configurations detect a missing group lock, a snapshot
taken before waiting for that lock, and separate history/lookup commits.
Schema 35 uses the existing atomic writer-fenced migration boundary.

Every model that holds a machine lock treats it as mutual exclusion between
the transactions that take it. The lock is `SELECT ... FOR NO KEY UPDATE` on
the machine row (`history.rs::MACHINE_LOCK`), which conflicts with itself, with
`FOR UPDATE` and with `FOR SHARE` exactly as `FOR UPDATE` did, so moving to it
from `FOR UPDATE` changed no modeled step. It differs only in no longer
conflicting with `FOR KEY SHARE`, which only foreign-key checks take, and no
model orders anything by a foreign-key check. Usage recording, whose order
against a forget had rested on such a check, takes the group lock first
instead (see `docs/internal/records.md`). A machine's records have a lock of
their own since schema 47 (`history/locks.rs::RECORD_LOCK`, on the
`mash.record_state` row that holds its record revision), which the models
of memory transactions below hold where they say the machine's lock;
`RecordLocks` checks how the two locks divide the writers.

Requires Bash, Java 11+, GNU `timeout`, `sha256sum`, and `curl` for installation.
The checker is the fixed [TLA+ tools v1.7.4 release](https://github.com/tlaplus/tlaplus/releases/tag/v1.7.4),
verified against SHA-256
`936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88`.

```bash
just protocol-tools       # Explicit download; no Cargo or model assets involved.
just protocol-check       # All configured models and expected counterexamples.
```

`just protocol-check` uses the repository's `DEV_RUN` launcher (`agent-test` on
Xenia). TLC uses one worker, a 1 GiB Java heap and a 120-second timeout per
configuration. This is independent of Rust compilation and disposable Qdrant
services. CI runs it as a separate job, also required by the deployment gate.

Use the model name for a focused check on Xenia.

```bash
agent-test bash protocol/check.sh ServiceViews
agent-test bash protocol/check.sh --self-test
```

Elsewhere, omit `agent-test` if unavailable. On macOS install GNU coreutils and
put its `gnubin` directory on PATH. Override `MASH_PROTOCOL_ARTIFACTS` to choose
an output directory outside the checkout. The default on Xenia is
`/home/james/scratch/mash-artifacts/protocol`; elsewhere it is
`${XDG_CACHE_HOME:-$HOME/.cache}/mash/protocol`. Each run prints its unique log
directory and copies the exact checked model/configuration there. Java temporary
files, TLC states and counterexamples stay in that directory. Checks never
download tools implicitly and reject an unexpected jar checksum.

An expected counterexample succeeds only with TLC's safety-violation exit code
and the named invariant violation. Syntax errors, timeouts, unexpected
invariants and missing tools fail the command. Negative configurations deliberately
break the modeled contracts, including the historical replay-ordering bug below.
A green suite establishes properties of these bounded abstractions only.

## Durable source ingestion

Source paths beginning `history/` or `store/` are relative to
`crates/mash-history/src/`, those beginning `delivery` or `shared/` to
`crates/mash-protocol/src/`, and those beginning `views/` to
`crates/mash-search/src/`. Other paths include their repository location.

### Source ingestion

`SourceIngestion` specifies direct ingestion into PostgreSQL. Its input is one
already sealed durable source job with
four immutable commands, BeginSource, two AppendMessages and CommitSource.
It models each command's durable client enqueue, network transmission, atomic
server transaction and receipt, client checkpoint persistence and queue removal.
Delivery sequence advances for every command. Canonical history and its revision
change only at CommitSource. A lost response permits receipt replay while keeping
the source contribution intact. A process interruption preserves committed
database state and durable client files. A transaction interrupted before commit
has no durable effect.

The command and receipt types live in `crates/mash-ingest/src/ingestion.rs`.
`Enqueue` and `Acknowledge` map to the client's upload queue, one SQLite
database (`delivery/store.rs`). `Queue::seal` and `Queue::commit_seal_group`
(`delivery/sealing.rs`) commit every job before any of its commands is sent.
`Queue::acknowledge`
(`delivery/acknowledging.rs`) records the receipt, deletes the acknowledged command and,
with a job's last command, advances its source checkpoint in one
transaction, which is the model's one `Acknowledge` action; earlier releases
wrote the checkpoint and removed the command file as two steps. `Apply` maps to the transaction in
`crates/mash-history/src/history/ingestion.rs`. It locks the machine row through
`HistoryStore::write`, applies the command, and commits its digest-bound receipt
and delivery sequence together. `Replay` returns the stored receipt for matching
bytes. Staged messages become canonical through `ingestion/commit.rs` only after
the source's final count and active scan have been checked.

`IngestionBatch` collapses each source to its final commit, with two source
jobs. The client can stage and seal jobs independently or together. `Stage`
adds a whole job under a SQLite savepoint. `Seal` commits the group.
`Queue::front` and `Queue::batch` expose commands only after the commit.
`IngestionBatchEarlySend` checks that exposing staged jobs violates
`DurableBeforeSend`. The client can transmit either a single commit or a
contiguous group. `Queue::acknowledge_sent` records all receipts in one SQLite transaction.
After a crash, the queue retains either the entire unacknowledged request or
the committed checkpoint prefix. Reopening can replay a shorter request. The
receipt head abstracts the digest-bound receipts already covered by
`SourceIngestion`. `HistoryStore::ingest_group` applies all new commands and
receipts under one PostgreSQL transaction, including when a group starts with
replayed receipts. An error rolls back every new command in that request.
`Queue::batch` keeps a delta job separate because its rejection may require
resending its source before another job. `Store::ingest_batch` holds the
machine lock through the commit and search refresh and only then answers.
The model does not model search publication, which remains a separate
recoverable write. `IngestionBatchSplit` checks that publishing only the
first command of an admitted group violates batch atomicity.

Schema 23 (`crates/mash-history/migrations/23_history.sql`, the build's first
migration) creates the message metadata projection, the table
`mash.message_analytics`, as one ordinary PostgreSQL table. Schema 24 adds each
message's origin to `mash.messages` and to the projection; the message writer
(`history/writing/message.rs`) stores it in the same statements as the rest of the row, so it
adds no write, commit or acknowledgement step. Its migration replaces the
writer guard in the same transaction as the columns, the fencing every schema
change already uses. Schema 25 adds each chat's start to `mash.chats` the same
way: `begin_chat` writes it in the chat's own insert, inside the existing
`Apply` transaction, and the migration replaces the guard in its own
transaction, so neither adds a modeled step. Schema 26 adds no write at all:
it appends each message's stored content fingerprint to the analytical views
and builds a partial index on the projection, in one migration transaction
that replaces the guard first. Your month's kept facts are an Insights-side
copy keyed by a fingerprint read through the restricted reader; they are not a
views store, never certified, and a stale copy is only re-measured, so they add
no modeled state either. Forgetting a chat deletes those copies and the written
reflections that name it after the forget transaction commits, outside it and
best effort, under the Insights reflections and written-sections file locks; a copy it misses is
invalidated when its period is next read, so this adds no modeled step.

The native reflection handler preserves this boundary:
`mash-server::mutations::forget` and `memory::mutate` await
`insights::forget_reflections` only after canonical commit, and
`insights/reflection/forget.rs` first drains both existing native admission
slots, then retains them through the blocking cleanup of both stores. This
puts a successful scan after already-admitted native saves, while the fair
admission queue holds later requests. A timeout does not retry or reverse the canonical mutation. It changes
the implementation of the existing best-effort copy removal, not canonical
acknowledgement ordering or the ingestion model's state transitions.

`PrivateCopyCleanup` separately bounds this native private-copy interleaving to
three requests and the actual two admission slots. It checks that a successful
scan cannot be followed by a save of already-captured forgotten content.
`reflection/service/paid.rs` checks committed group tombstones before merging
an incoming scoring response; the history lookup returns only bounded numeric
batch positions, and admission remains held across the lookup and durable save.
This also covers an old response admitted as a new request after cleanup.
The required `PrivateCopyCleanupNoDrain` counterexample shows why a file lock
alone is insufficient; `PrivateCopyCleanupNoIncomingCheck` shows why draining
existing writers cannot protect against future stale responses by itself.
`reflection/forget.rs` tests exercise one and two admitted native writers,
both stores, group isolation and admission timeout. The actual canonical
late-response regression verifies forgotten score inputs stay absent while
unrelated paid entries and token costs remain durable after source rejection.
The model does not assert cleanup success after a timeout or filesystem failure,
cover separate legacy Python writers, or prevent deliberate reintroduction
under new identities. It assumes committed tombstones are visible to the
lookup; the PostgreSQL implementation and its group scope require real tests.

Releases through 0.4.2 kept it in a TimescaleDB hypertable. `ChatWrite::finish`
(`history/writing.rs::derive`) brings it up to date after deriving turns and
tool activity, by difference since schema 39, through the same transaction
connection. The projection's chat foreign key cascades
deletions within that transaction. These writes belong to the existing `Apply`
action. Projection failure therefore rolls back canonical changes and the
receipt together. The model's actions and commit assumptions remain unchanged.
Nothing creates storage for the projection at write time, and it is written
and read with the transaction's ordinary visibility. The disposable database
tests in `history/tests/message_analytics.rs` cover replacement, correction,
forgetting, cascading deletion and failed projection population at this
boundary.

`NativeTransactionRetry` expands the internal deadlock, outer rollback and
bounded retry steps within an ingestion call. `SourceIngestion` keeps `Apply`
as the successful native commit. Aborted attempts publish no receipt or delivery
sequence, and every new attempt repeats the digest-bound receipt check under
machine admission. The retry model also covers terminal handling of uncertain
COMMIT outcomes and errors outside the accepted retry boundary.
The finite post-rollback delay holds no database locks and is abstracted by
stuttering before renewed admission. Its source mapping records the timer
completion assumption and the ten-writer native contention regression.

The model assumes exclusive admission of one client instance and sequence
(`writer.lock`), immutable sealed job contents, and that every queue
transaction is durable once it commits. The queue syncs each commit
(`synchronous=FULL`, `F_FULLFSYNC` on macOS) for that reason: with commits
that a power loss may roll back, an enqueue already sent and applied could
be lost and its sequence reused for different bytes, which the service
refuses for good. It does not establish those assumptions,
power-loss durability, scan reconciliation, tombstone handling, attachments,
multi-source ancestry, multiple writers or Qdrant certification. Those require
separate implementation checks and the corresponding existing protocol models.

The positive configuration checks canonical visibility only at source commit,
receipt atomicity, payload identity, checkpoint ordering and retention until
acknowledgement. Under weak fairness of delivery operations, it also checks
completion after failures stop. The queue's restart and interruption tests in
`delivery/tests.rs`, and PostgreSQL receipt/concurrency tests in
`history/ingestion/tests.rs` and `history/ingestion/concurrency_tests.rs`, check
the corresponding implementation boundaries; `delivery/tests/crash.rs` kills
a process at each queue transaction's boundary, before and after its commit,
and reopens the queue. Five negative configurations independently
exercise premature checkpoints, split receipts, early canonical visibility,
deleting a command in a write of its own before its receipt (`PrematurePrune`)
and conflicting retries. The focused command
`agent-test bash protocol/check.sh SourceIngestion` checks the positive case
and all five expected counterexamples. The negative configurations deliberately
change the model's contract. They complement the Rust boundary regressions.

Outside the model, each computer's queue state carries a `generation`
(`GENERATION` in `delivery.rs`). `Queue::open` discards a queue whose stored
generation differs from the build's, including one written before the field
existed, which counts as 0: it deletes the queued jobs, checkpoints and
bases, creates a new installation identity with no acknowledgements, in one
transaction, and every source is then read and uploaded again. An earlier
release's files (`delivery/legacy.rs`) are imported in the transaction that
creates the database, or discarded the same way when their generation
differs, and removed only after it commits. `status::instance` and
`status::inspect` report such a queue as absent. The generation was raised
for 0.5, whose service starts a new, empty history database that holds none
of what earlier queues recorded as uploaded. `SourceIngestion` starts from an
empty queue and an empty server record for its machine, so a discarded queue
re-enters the model at its initial state. That holds only under an assumption
the model does not check and the code does not verify: a generation change
always coincides with a service that has no record of this machine's uploads.
A build that raised the generation against a service that kept its history
would upload every source again under a new installation identity, which the
model does not describe. `a_queue_about_an_earlier_history_database_is_replaced_when_opened`
in `delivery/tests/legacy.rs` checks the discard, the absent status and that a
queue of the current generation is kept; the same file checks the import,
an import interrupted before and after its commit, and refusals that leave
the files unchanged.

`drain` in `shared/client/ingestion.rs` resends the front command when the
service answers busy (its own retryable 503: mutation capacity, its wait
queue, or a database connection not free in time), pausing with bounded doubling and
giving up after a total deadline, instead of ending the pass. This adds no
model action: a busy answer before `Apply` is a `Crash` that loses the
in-flight request, one that hides a committed `Apply` is a `Crash` that loses
the reply, and the resend is `Send` again, answered by `Apply` or `Replay`.
The model already lets `Send` repeat any number of times while the command
stays journaled and unacknowledged, so `AtomicReceipts`, `ImmutableCommands`
and the checkpoint ordering cover the in-process resend exactly as they cover
the resend after reopening the queue. Every other failure still ends the
pass. The tests in `shared/client/ingestion/tests.rs` check one write per
command across busy answers before and after a commit, the deadline, and that
a refused command is not resent.

### Usage diagnostics outbox

`UsageOutbox.tla` models one durably captured event and its stable ID through
offline capture, reconnect, delivery, acknowledgement loss, replay, erasure
and expiry. Delivery follows the node's configured delivery setting.
The model starts with that decision and checks the resulting
transport behavior. Erasing or expiring an event removes its stored row.
The service checks the same fence before accepting a delayed send.

The three counterexamples allow duplicate writes, accept stale events or
send local-only events. Each violates its corresponding invariant.

### Rejected source delivery

`RejectedSourceDelivery` covers a conflicting source commit followed by a
repaired source. `Apply` maps to the outer transaction in
`history/ingestion.rs` and its savepoint in `history/ingestion/rejection.rs`.
Reconciliation failure rolls back the savepoint. The outer transaction retains
the previous canonical contribution, marks the source rejected, removes its
staging and commits the delivery sequence with an immutable rejection receipt.
`Replay` returns that receipt after an interrupted response. `Acknowledge` maps
to the transaction in `Queue::acknowledge`; it advances delivery while
preserving the last successful source checkpoint and deletes the acknowledged
command. The client reports the rejection after acknowledgement, so a
subsequent indexing attempt can read the repaired source.

The model checks atomic rejection, receipt identity, canonical preservation and
checkpoint ordering. Weak fairness after failures stop establishes completion
of the repaired source. Three deliberate mutations split rejection from receipt
persistence, checkpoint a rejected source, or change its replayed outcome. The
corresponding counterexamples establish that each guard is exercised. The model
uses two sealed source commits and abstracts parsing, staging chunks and source
content. It assumes one admitted client and durable file writes. Ordinary
transport failures retain the queued command until an authenticated matching
receipt arrives.

The PostgreSQL regression
`postgres_ingestion_claude_current_reading_replaces_old_copy_and_rejects_conflict`
checks transaction rollback, reopened receipt replay, changed-digest rejection,
retained history, staging cleanup and repaired-source coverage. The queue test
`delivery_rejected_source_receipt_survives_crash_without_advancing_source_checkpoint`
interrupts after the acknowledgement commits. The transport
test `ingestion_transport_acknowledges_durable_rejection_after_lost_response`
checks identical replay after an ambiguous response and durable acknowledgement
before surfacing the rejection.

### Source deltas

`SourceDelta` covers a source sent as a delta against the base the client kept
(GitHub #351; design in "Source deltas and applying by difference" in
`docs/internal/shared-api.md`). `Read` is the agent changing its history:
appending, rewriting or rewinding. `Capture` maps to
`delivery/capture.rs::enqueue`: a delta when a non-empty prefix of the kept base
still begins the source (`delivery/base.rs::SourceBase::continues`, comparing
chain values), else the whole source; the model lets the client choose the
whole source anyway, as a base outside its window does. `Apply` is the
`CommitSource` transaction: `history/ingestion/commit.rs` checks the base
(`commit/contribution.rs::holds`) before writing anything, rejects a delta whose
prefix the service no longer holds through the savepoint in
`history/ingestion/rejection.rs`, and otherwise replaces the stored source from
the base on; a forgotten chat's attempt is discarded first, delta or not.
`Replay` is the stored receipt. `Acknowledge` maps to `Queue::acknowledge_sent` in
`delivery/acknowledging.rs`: one transaction records the receipt and keeps the base on
`Applied` or deletes it on any other outcome (`delivery/base.rs::keep`);
`scan.rs` then sends the whole source in the
same pass. `Forget` is `history/forget.rs`; `Remove` is a complete scan of the
same client that no longer finds the source, so it falls between that client's
jobs and leaves the kept base behind.

The model checks that the service always holds what sending every source whole
would hold (`Equivalent`), that a tombstone wins, that a kept base was applied
(or belongs to a forgotten chat, whose commits are discarded), and, under weak
fairness after failures stop, that the service comes to hold the agent's
history. The deliberate mutation `SourceDeltaNoBaseCheck` applies a delta
without the service's check; after a removal its stale base yields a mixed
source and violates `Equivalent`. `SourceDeltaBaseAtSend` keeps the base when
the job is sealed rather than on its applied receipt, so a commit whose answer
is lost becomes a base that was never applied, violating `BaseWasApplied`. With
the service's check that base costs a rejected delta, not history; the model
keeps the client honest anyway.

A Claude Code source's lineage is modeled as a set of entries beside its
messages. With a delta the client sends only the entries its kept base lacks,
and only when the source lost none of the base's
(`delivery/base.rs::lineage_delta`); the service adds them and rejects the
commit unless its lineage then has the client's digest of the whole one
(`commit/contribution.rs::lineage`). `SourceDeltaLooseLineage` drops the
client's condition and still passes: the service's check refuses such a delta.
`SourceDeltaNoLineageCheck` drops both, and a source that lost an entry
violates `Equivalent`. The model assumes one admitted client, durable files,
messages abstracted to two values and lineage to two entries, sources of at
most two messages, one read and one removal, and collision-resistant chain
and lineage digests, which lets prefix and set identity stand for digest
equality. Earlier releases wrote the base file after the queue state, not
atomically with it; the base is now in the receipt's transaction, which is
what the model's one `Acknowledge` action always described.

The service's application by difference adds no modeled step: the stored
source, the chat and every derived row are written in the same `Apply`
transaction as before, with the same receipt, and the search refresh still
follows the commit, so `SourceIngestion`, `RejectedSourceDelivery`,
`IngestionForgetting` and `CommitCertify` are unchanged. Deriving a written
chat from the messages it writes, and keeping a row written from an equal
message, change what the transaction reads, not its steps. Schemas 39 to 41
only add columns and replace the writer guard in their migration transactions,
as every schema does. Resuming a file's parse from where it stopped is the
client's own cache of its reading: a resumed read gives what a whole read
gives (`parsers/fold_tests.rs`), so it adds no ingestion step. Its separate
durable writes are covered by `ParserCache` below. `postgres_writing_by_difference_equals_writing_whole`
(`history/writing/tests.rs`) checks the chat writer against deleting and
rewriting the chat; `postgres_a_source_sent_as_deltas_equals_it_sent_whole`
(`history/ingestion/delta_tests.rs`) checks deltas, rewinds, truncation,
removal, forgetting and replayed commits against whole sources through the
service's ingestion; `delivery/base/tests.rs` checks the client's choice of
base against the messages themselves and the base it keeps after applied and
rejected commits.

### Resumable parser cache

`ParserCache` checks the ordering of `mash_ingest::resume::Kept::save` and
`mash_model::platform::durable::{append,replace,remove_file}`. `BeginAppend`
truncates an unpublished tail to the manifest's retained length; `AppendLog`
extends and syncs it. `BeginReplace` removes and syncs the old manifest
before `ReplaceLog` atomically replaces the log. `Publish` atomically
replaces the manifest only after the log is durable. `Crash` discards only
in-memory progress at any of these boundaries. `Recoverable` requires every
retained manifest to describe an exact prefix of its log; no manifest means
the source is read again. `ParserCacheOldManifest` omits invalidation before
replacement, and `ParserCacheEarlyManifest` publishes an append before its
log: both must violate `Recoverable`.

The custom inbox's normalized append cache
(`crates/mash-ingest/src/inbox/resume.rs`) uses these same durable steps.
Its manifest names the last source commit and its normalized log length;
source bytes after that commit are read again until published. Retained
source bytes are verified through the shared `prefix::capture_from` proof.
The inbox's cut-point and rewritten-prefix tests exercise this mapping;
the model does not prove the interchange decoder or exporter correctness.
Schema 42 only extends the chat-provider constraint and replaces the writer
guard in the existing transactional migration; it adds no persistence step.

An index pass parses several sources at once
(`crates/mash-protocol/src/delivery/scan.rs`, `[index] parallel_reads`). Each
cache still has one writer: a pass parses a source at most once at a time
(`scan/order.rs` names each source once, and a delta's whole resend parses
after the first parse ended), and every parse holds a share of the upload
queue's writer lock (`Queue::writer`), so another ingestion client cannot
take the queue, and with it the caches, until the last parse ends. The pass
alone decides which sources to parse and queues each parse's commands in
the order it started them, so the upload queue keeps one writer and its
sequence; `SourceIngestion` and `SourceDelta` are unchanged. No model
changes.

The model has one writer (the upload queue's existing lock), two abstract
records with two possible values, atomic file replacement and successful
file and directory synchronization. It checks safety, not liveness, source
fingerprint strength, disk corruption or power-loss behavior of filesystems.
Parser state equality and a torn append within an unpublished tail are
checked in Rust: `parsers/fold_tests.rs` and its `cache_tests` module compare
recovery to an independent whole-file parse. Cache log compaction uses the
same invalidate, replace and publish sequence. The service never trusts a
cache as evidence of acknowledged history; `SourceDelta` still checks that.

### Forgetting during ingestion

`IngestionForgetting` covers a source already being uploaded when its chat is
forgotten. `Begin`, `Append` and `Commit` map to the per-machine transactions in
`history/ingestion/sources.rs` and `history/ingestion/commit.rs`. `Forget` maps to
`history/forget.rs`, which commits the tombstone and removes canonical history,
memory evidence and staged bodies. The discarded attempt keeps its counters so
late chunks can advance delivery and drain the sealed client job. The model
checks that retained metadata and bodies stay erased and that delivery can
finish under weak fairness. Content-free source stamps survive the same forget
transaction so `Observe`, mapped to `history/ingestion/scans.rs::observe`, can
accept an unchanged source on the next scan. The model separately checks that
this follow-up completes. Two deliberate mutations retain existing staging or
accept late bodies and must violate `ForgottenStaysErased`. A third drops the
acknowledged stamp and must violate `AcknowledgedStampRetained` after a committed chat is
forgotten.
`postgres_ingestion_forget_drains_queued_sources_without_resurrection` checks the
database boundary with messages, attachments, lineage and receipt retries.
The model abstracts those payloads into a count. It excludes multiple chats,
physical storage reclamation and Qdrant deletion, which require separate checks.

### Source coverage

`SourceCoverage` models three source identities across two providers and a
restricted time range. It tracks unresolved failures independently of the
retained rejection table. Rejection, successful source commit or validated
observation, and authoritative scan completion map to
`history/ingestion/scans.rs`. A completed authoritative scan may clear only
absent sources inside its provider and time range. Partial and unrelated scans
preserve the remaining failures. `history/ingestion/head.rs` includes all retained
rejections and source interpreter versions when reporting coverage. The model
starts with any subset of sources carrying an older or unknown interpreter
version, including the zero version retained by legacy archives. A successful
current-version source commit or validated observation clears that source's
version obligation. A complete authoritative scan may also remove an absent
source inside its scope. The model checks that a successful scan cannot certify
complete history while a known failure or stale source remains unresolved.
`SourceCoverageLatestScan` deliberately clears earlier failures at scan start
and must violate `CompleteHasNoUnresolved`. The PostgreSQL regression
`postgres_rejected_source_requires_repair_or_complete_in_range_absence` exercises
repair, narrow scans, other providers and authoritative removal.
`SourceCoverageRetainedVersions` deliberately ignores retained interpreter
versions and must violate `CompleteHasCurrentSources`.

Since schema 48 a scan says how much of its agent's history it reads
(`StartScan.selection`, `ingestion_scans.selection`): everything in the
configured range (`whole` in the model, two agents' full scopes), a more
recent range (`recent`, `--since-days`, the scope `{"new"}`), or only the
files holding named sessions (`sessions`, a memory save's pass, any one
source and never authoritative). `missed` is what discovery may not have
found: an incomplete scan may have missed anything in its scope it did not
see, a complete whole or recent scan found everything in its scope and a
complete sessions scan only what it saw; the initial state lets any agent's
last whole scan have been incomplete. Coverage (`history/ingestion/head.rs`,
`coverage.sql`) keeps an agent open while its latest whole scan is incomplete
or outdated, and while a narrower scan since it did not finish
(`wholeOpen`, `narrowOpen`); a narrower scan that completes changes neither.
`CompleteHasDiscoveredSources` requires that complete history leaves nothing
possibly undiscovered. `SourceCoverageLatestDiscovery` takes each agent's
latest scan of any reach, as coverage did before schema 48, and must violate
it: an incomplete whole scan followed by a complete recent or sessions scan
reads as complete. The PostgreSQL regression
`postgres_a_narrower_scan_never_hides_an_incomplete_scan_of_everything`
follows that sequence and an interrupted session scan through coverage, and
`postgres_archive_carries_the_scan_that_decides_coverage` an archive's scan.
The model abstracts modification timestamps into membership of the scan's
scope and interpreter versions into current or stale. It omits concurrent
machines and an agent with only narrow scans, which coverage reports as
unverified. Each agent has its own interpretation version
(`mash_ingest::certificate::interpretation_version`): `coverage.sql`
compares each agent's latest whole scan and each source with its own agent's
version, so the model's per-scan outdated flag and per-source stale flag
already stand for that comparison, and making versions per agent changed no
model. A one-agent change starts with only that agent's sources stale, one of
the initial states the model checks.

`ObserveSources` (protocol 2) carries up to 1024 unchanged sources.
`scans::observe_batch` checks the active scan and joins the supplied keys and
stamps to committed contributions inside the command's one `Apply` transaction.
Every source is seen, or a mismatch fails the whole command. The model
represents this as consecutive validated observations with one transaction
boundary. Its state and step definitions already cover that execution.
The client queues a batch without a checkpoint, because a batch names only
sources whose checkpoint already holds that stamp, and before `FinishScan` in
the same durable queue, so the scan cannot finish before the batch applies.
`postgres_ingestion_observation_batch_keeps_sources_or_refuses_whole` checks
the transaction boundary.

### Source eligibility for search

`SourceViewReadiness` checks source eligibility at both certification and
readiness boundaries. `SourceChange` maps to the PostgreSQL head update in
`history/ingestion/head.rs`. `Prepare` captures the revision and source
certificate in `store/sync.rs::certify_inner`; `Stamp` represents
its separately awaited Qdrant metadata write. `Current` maps to
`Store::views_current` and `Store::readiness`. Both require the current source
certificate to permit views. Complete and incomplete current-version sources
permit certification. Pending and unverified sources do not. Canonical history
reads remain available throughout these transitions.

The model permits source changes between preparation and the Qdrant write.
Its 72 bounded states cover two canonical revisions and the four source
states. The missing-read-guard and missing-write-guard configurations each
produce their named expected counterexample. It abstracts document writes to
one revision marker and excludes multiple owners, physical durability and
ranking. Actual PostgreSQL/Qdrant regressions
`postgres_ingestion_search_interruption_repair_and_forget_privacy` and
`postgres_empty_scan_and_retained_source_versions_control_view_readiness`
cover pending scans, retained unknown interpreter versions, interruption and
replay, canonical readability, and certification of an explicitly completed
empty scan at revision zero. An untouched service has no completed head and
is reported as unready by status and installation inspection.

### Saved analytical reports

`AnalyticalReports` covers the private report-definition files in
`insights/src/mash/insights/reports/store.py` and the staged native implementation
in `crates/mash-server/src/insights/reports.rs` and `reports/files.rs`.
`Acquire` maps to the cross-process `.lock` acquired by `files::lock`,
`Check` to `check_revision`, and `Commit` to atomic replacement,
unlink, or the final revision check before returning an in-memory query result.
`Crash` covers interruption before replacement. Replacement followed by a lost
response has the same durable state as `Commit`. Two edits, one deletion and one
refresh start against the same revision. The model checks that a stale operation
is rejected, and its missing-guard variant must violate `RevisionChecked`.
It assumes the filesystem's atomic replacement and the file lock work as
specified. It does not establish power-loss durability or the freshness of a service query. Report result rows are never persisted. Python tests cover concurrent
edits, delayed refresh after deletion, interruption before replacement, and
definition-only persistence. The native store's `refreshed_definition` performs
the final revision check under that same lock. Its caller retains its admitted
query result across this check, attaches it immediately to the returned
envelope and admits the combined response; the store neither copies nor
persists that result. An edit after the check may proceed, as it could after
the released `complete_refresh` returned. No ordering or atomicity change is
made to this model. Native tests cover cross-instance concurrent edits,
revision changes during external work, deleted refresh targets, preserved
historical files and definition-only writes. The native module remains
test-gated until service integration; the model does not assert activation.

Full report definitions in `reports/document_store.py` follow the same lock,
revision-check and atomic-replacement ordering. The staged native
`insights/reports/documents/store.rs` reuses `reports/files.rs::lock` and the
platform durable file operations. It stores definitions only in the separate
`documents` directory, with its released four MiB limit. Its incoming and prior
definition capability checks occur before replacement, so an older reader
cannot erase an all-history question it cannot represent. Calendar preparation
does not write a file. Native tests cover concurrent document revisions,
unchanged reads, failed capability checks, symlink rejection and bounded
definition-only writes. These map to the existing model without a semantic or
ordering change; authenticated service orchestration remains separate.

### Supervisor actions

`WatcherShutdown` refines the completed `StopWatcher` boundary in
`NativeRollout` with one admitted watcher pass. `RequestStop` is systemd's
SIGINT to the main watcher: canonical Ansible installs and reloads
`watch-stop-policy.yml` before deployment, and `Rollout::watcher_stop_policy`
checks the effective signal, mixed kill mode, infinite stop grace and disabled
SIGKILL escalation. SIGINT preserves old binaries that only understood that
signal. New watchers register both SIGINT and SIGTERM in
`mash-model::platform::shutdown::ShutdownSignal` before admitting work;
`cli/cli/watch.rs` forwards either into the watch channel. `Finish` maps to the
acknowledged supervisor stop after the awaited pass in
`app/watch.rs::run_with_intervals` finishes and its leadership lease is released.
A pass ending alone does not permit the controller to advance while the
supervised process remains alive. `Deadline` is the bounded controller timeout
of its systemctl client. The supervised pass may finish later, but that
uncertain rollout never checkpoints or stops the old service automatically.
`Rollout::units` accepts only exact active and inactive states. In particular,
is-active exit 3 with deactivating means an earlier watcher stop is still in
flight, not that it is safe to skip waiting. `WatcherShutdownTransition`
deliberately misreads that later observation and must violate
`OldServiceUntilDrain`. The post-drain readiness check can only refuse this
workflow; it does not permit an earlier stop or alter its durable transitions.

The model does not assert indexing success or search certification; a drained
pass can still fail, and readiness remains a separate requirement. It assumes
systemd implements the validated stop policy and excludes outside operators
killing processes. The wrong-signal and force-kill mutations must violate
`AdmittedPassNeverKilled`; advancing before drain must violate
`OldServiceUntilDrain`. Subprocess signal/drain tests and an expired systemctl
observation regression exercise these source boundaries, without claiming
that TLC proves the OS or services implement them.

`NativeRehearsal` maps the fresh-clone lifecycle in
`crates/mash-host/src/native/deployment/rehearsal.rs`. A new private job directory
and a durable `creating` receipt precede CREATE DATABASE. PostgreSQL may commit
that create before the helper receives its acknowledgement. Only an acknowledged
create permits automatic DROP, including after restore or migration failure;
an uncertain create leaves its receipt for inspection. Reusing the job directory
fails before a second create. The model checks receipt ordering, no blind retry,
and acknowledged ownership before deletion. Its two deliberate variants must
violate `DropOnlyAcknowledged` and `NoBlindRetry`; matching tool-boundary tests
cover create failure and cleanup after restore failure. The model assumes unique
random database names and successful durable filesystem writes, abstracts dump
contents, and does not claim cleanup after a crash or an unacknowledged mutation.
Those outcomes require inspection of the retained private receipt.

`NativeShutdown` models the Linux native owner's graceful PostgreSQL stop
in `crates/mash-host/src/native/owner.rs` and the systemd definition in
`native/launch.rs`. The observation deadline may pass while a checkpoint
continues. The owner retains its lock until PostgreSQL's exit is observed;
the generated unit disables SIGKILL escalation. A leftover PostgreSQL that
does not exit within the start's bound prevents a replacement from starting.
The model distinguishes a caller timeout from a completed stop and checks
that neither the deadline nor a success report kills a checkpointing process.
`NativeShutdownForceKill` deliberately restores forced termination and must
violate `NeverKillCheckpoint`. The Rust delayed-checkpoint regression tests
this boundary with a real child process. The model assumes the owner and
host remain alive and abstracts the other children's ordered shutdown;
external kills, power failure, launchd behavior and eventual checkpoint
completion are outside its safety claims. It claims no bounded shutdown
liveness when the database or disk never finishes.
The model abstracts frontend crash-loop and schema-refusal states. The owner
records those already-exited children as stopped when shutdown is requested,
retaining their error and restart count. A Rust boundary regression covers
both cases; real native rollback acceptance exposed the missing transition.

`ServiceControl` models dashboard supervisor actions in
`crates/mash-dash/src/services/operations.rs`. `Acquire` is the OS-held per-service lock;
`Receipt` is the completed create-new request write and file sync (plus directory
sync on Unix); `Send` is the one manager invocation; `Finish` is the result
receipt. A process crash releases the lock but retains receipts. Repeated IDs
read the receipt and cannot resend, including when the result is unknown.
The model checks at-most-once submission per ID, not supervisor readiness,
exactly-once effects, or exclusion of externally initiated operations. Different
IDs are different user requests. Browser cancellation leaves the detached worker
running. Partial/corrupt receipts fail closed in Rust; the model abstracts them
as durable receipts because both prevent resubmission. Filesystem power-loss
durability, especially directory persistence on Windows, is not established by
these checks. The missing-receipt configuration deliberately sends before the
receipt and must violate `AtMostOnce` after crash/retry. The matching Rust
regression checks interrupted receipts and target/action ID binding. Runtime
schema reporting adds observational data only and does not change the existing
`RuntimeUpgrade` admission protocol.

## Service and client ordering

### Dialogue topic publication

`DialogueTopics` covers a service-owned hierarchy built outside canonical
transactions. `Capture` maps to the repeatable-read snapshot in
`mash-history/src/history/topics/dialogue.rs`: the full database machine
roster, source revisions, chat and turn revisions, masked dialogue fingerprints,
tombstones, exact preparation/embedding/grouping/keyword recipe and the expected
hierarchy generation. Authorized sources with no history remain explicit in
the certificate. All paths below are under `crates/`.

`Compare` maps to `topics/dialogue/publication.rs`. Its transaction takes
`SHARE` locks on `machines`, `chats`, `turns`, `messages`, `message_payloads`
and `tombstones`, then the group publication advisory lock, recomputes the
certificate and checks the expected generation. Every canonical mutation
takes conflicting `ROW EXCLUSIVE` table locks. The transaction holds its
locks through `COMMIT`, which atomically replaces topics, memberships, method
provenance, mappings and the certificate. No Qdrant mutation is involved.
`mash-server/src/roster.rs` separately holds an asynchronous write fence across
admission, roster replacement and retirement; publication holds its matching
read fence while comparing the authorized roster and committing. A source
added without any chats is therefore consequential too.

`Publish` is that database commit. `Abort` represents cancellation, refused
certificates, lock/deadlock errors and transaction rollback before commit;
none publishes partial state. A lost commit reply is ambiguous and never
automatically retried as a mutation. Subsequent maintenance first reads the
stored certificate. The model allows canonical writes, forgetting and roster
changes between capture and comparison, but excludes them while the real
publication fence is held. It checks publication-time source validity,
generation monotonicity and absence of resurrection. `EarlyRelease` demonstrates
why a check followed by releasing the fence is insufficient;
`NoGenerationGuard` demonstrates two builds overwriting a newer generation.

The bounds are two captured builds, two canonical revisions, one roster
change and one forget. The model does not establish label quality, lock
fairness, PostgreSQL power-loss durability, filesystem roster reload timing,
vector correctness or masking. Disposable database tests exercise real
snapshot/cache reuse, generation and source refusals, scoped labels/centroids,
and publication racing forget. Work allocation is bounded before grouping:
20,000 canonical turns and 64 MiB of prepared evidence. Reads never build or
call a model; automatic maintenance requires an already installed local
embedding model and does not initiate remote requests.

Selected topic responses are a separate read boundary. The restricted
snapshot in `history/analytics/topic_selection.rs` reads memberships and
selected message identities together, then checks the canonical source
revision again after centroid assembly and encoding bounds. The endpoint in
`mash-server/src/stored_topics.rs` checks it once more after response shaping
and masking, while still holding the authorized-roster read fence. A forget
between the snapshot and that check refuses the response with `SourceChanged`;
marking old evidence stale would be insufficient. The real HTTP regression
`stored_topics_http_final_read_refuses_a_forget_after_shaping` pauses there,
commits an actual canonical forget, and requires refusal without members.
`DialogueTopics` models publication, not this response window. That read
interleaving is covered by the deterministic backend test, not claimed as a
TLC invariant. The final check is the read's freshness boundary; it cannot
prevent a canonical write after the check or recall a response already sent.

These are table locks, so publication can briefly block canonical writers in
other groups. A canonical transaction that already holds a later table and
then requests an earlier one can deadlock with publication; PostgreSQL aborts
one transaction and the publisher returns the error without partial state.
Its ten-second lock timeout bounds lock acquisition. The model establishes
safety, not that every busy group eventually publishes or that every blocked
writer completes within that timeout.

### Search materialization and replay

`ServiceViews` bounds one owning API process, its per-machine mutex, two messages,
two canonical revisions and two settings identities. `CommitHistory` maps to the
PostgreSQL commit in `history/ingestion.rs`. The process-level machine lock in
`store/ingestion.rs::ingest` spans that commit and derived search
refresh. A request retry reads its immutable receipt and can repair unfinished
search work from canonical history.

`Invalidate`, `Clear`, `WritePoint` and `Certify` are separately awaited Qdrant
operations. Their implementation is `store/replay.rs::replay`,
`store/ingestion.rs::refresh_search`, and
`store/sync.rs::certify_inner`. Replay writes empty certification
before removing documents. Refresh invalidates certification, removes chats and
messages absent from canonical history, writes changed projections, and certifies
only after the writer finishes. Point writes use the bounded generated gRPC
client in `views/qdrant/api/grpc.rs` with completion checks and strong ordering.

The model checks that reported-current views contain the canonical projection
under the active settings. Fair repair eventually restores currentness after
edits, settings changes and interruptions stop. `ServiceViewsReplayClearFirst`
restores deletion before invalidation and must violate `NeverFalselyCurrent`.
`ServiceViewsLostDeletion` omits removal of absent messages during incremental
refresh and must violate the same invariant. Payload identity is checked
separately by `SourceIngestionChangedRetry` before a canonical commit.

Actual PostgreSQL/Qdrant regressions under `crates/mash-history/src/qdrant/tests/` cover
interrupted replay, retry after committed history, forgetting, recipe fencing
and canonical retention. The service process suite additionally restarts and
kills owned database containers, restores quiescent database backups and replays
after deleting owned Qdrant collections. It checks command receipts and canonical
revision across those operations.

The model assumes completed storage operations remain durable and ordered.
Settings change at a quiescent owner restart. Arbitrarily delayed writes from an
earlier process, power loss, independently restored inconsistent Qdrant collections
and multiple active service owners are outside its scope. Vector presence and
lexical-only readiness have separate actual-backend regressions in
`crates/mash-history/src/qdrant/tests/certification.rs`.

### Certification input and coverage merging

`CommitCertify` bounds two canonical revisions and permits prepared certification
metadata to reach the views write lock in either order. `Commit` represents the
PostgreSQL commit. `CertifyStart` captures a revision. `CertifyFinish` represents
the decision and awaited metadata write under `Store::views_write_guard` in
`store/sync.rs::certify_inner`. The current revision can advance
before that lock is obtained. A certificate retains its own input revision and
preserves a newer stored input marker. `CommitCertifyBug` stamps the latest head
onto older content and must violate `NoStaleContent`.

`CoverageMerge` refines the per-chat metadata merge under that same lock.
`Projections::merge_matching` prefers complete matching evidence and adds matching
evidence from the other certification. `retain_matching` removes stale
fingerprints. Both certifications reread stored metadata and canonical fingerprints
while holding the views write lock. The model bounds two chats and two overlapping
certifications. Its stale-evidence and lost-invalidation mutations must violate
`CompletedHasCoverage`. Actual-backend certification tests exercise both finishing
orders and preservation of the complete preferred projection over a partial one.
These models abstract cryptographic identities and projection completeness.
Source certificate eligibility has its own `SourceViewReadiness` model.

### Mutation admission

`MutationAdmission` bounds four requests, one or two active slots and two waiting
positions. `crates/mash-server/src/admission.rs` uses a FIFO semaphore for active
capacity and a separate semaphore for waiting handlers. `Arrive` covers admission,
queuing and overflow rejection. `Grant` includes an assigned wake that the handler
has not polled. `CancelBeforeWork` covers expiry or cancellation before work starts.
`StartWork` transfers the permit to the spawned task in `admission::run`.
`Disconnect` leaves that worker owning capacity until `Finish`.

The invariants bound workers and waiters, prevent overtaking and require every
active worker to own its permit. Under weak fairness of grants, worker start and
completion, queued requests resolve. Waiting time and throughput remain measured
properties. Rust tests cover FIFO, overflow, expiry, cancellation and detached
workers. The release-on-disconnect mutation violates `WorkOwnsCapacity`, and the
non-FIFO mutation violates `FairOrder`. The two-slot configuration checks the
same properties with concurrent admitted work.
The chart and Prepare route's `insights::dispatch::task` follows the same active-work
ownership rule: its blocking closure owns the shared Insights permit after
the HTTP caller times out or disconnects. Its two-slot semaphore has no
separate bounded waiting queue, so the model's FIFO waiting-bound claims do
not describe this route. The existing `Disconnect`/`Finish` transitions
cover the relevant ownership ordering without a new transition. Actual
router and detached-worker tests check the implementation; this abstract
model is not a proof of Rust scheduling or memory behavior.
A client that waits and resends after a busy answer (`drain`, above) arrives
as a new request after its earlier one is done; the model's requests are
already independent arrivals, so it needs no change.

### Runtime replacement

`RuntimeUpgrade` models one old runtime, two executable identities and at most
two admitted operations. `app/runtime.rs::Lease::ensure_current` checks identity
after the MCP mutation gate and before new work. CLI watcher polling can observe
replacement while an admitted operation runs. That operation finishes before
the old runtime stops. A restarted executable begins a new runtime.

`AdmissionChecked` requires the observed identity to match admission.
`NoLostAdmittedWork` preserves already admitted operations. Fair polling and
completion establish eventual watcher shutdown. MCP remains available for reads.
`RuntimeUpgradeNoGuard` removes the admission check and must violate
`AdmissionChecked`. Rust runtime, MCP queue and public CLI watcher tests exercise
those boundaries. Registry paths use the canonical configuration-file identity.
The model assumes file identity and OS locks behave as specified and excludes
power loss, old binaries lacking admission checks and installer coordination.

### Service activation

`ServiceActivation` maps both `tools/restart-systemd-api.sh` and
`tools/restart-dev-api.sh` to their pending-marker and activation boundary.
`Prepare` persists the recovery marker, `Stop` stops the previous process,
`Activate` persists the activation phase, and `Start` starts the candidate.
`Change` represents a candidate PostgreSQL migration or acknowledged mutation.
Failures before activation can restore the old executable and supervisor files.
Once activation starts, failures retain the recovery marker for forward recovery.

The checks require an interrupted activation to retain its marker and prevent the
old executable from restarting after candidate changes. `ServiceActivationRollback`
permits unsafe rollback and must violate `NoOldBinaryAfterChange`. The model
abstracts binary/unit/environment installation and assumes persisted marker writes
and exclusive operator admission. PostgreSQL atomicity, backup consistency and
database restart behavior are checked separately. Database restoration remains
an explicit operator action.

## Memory transactions

### Mutations and receipts

`Records` bounds two competing successors prepared against one record revision.
`Prepare` represents a retained caller request. `Commit` maps to the PostgreSQL
transaction in `history/records/mutation.rs::mutate_record`.
`HistoryStore::write_records` locks the machine's record state row (the record
lock; until schema 47 the machine row, see `RecordLocks`). The transaction checks the operation digest and saved
receipt, validates expected record revisions, writes changes, inserts the receipt
and increments the record revision before committing.

A repeated operation returns its receipt. A failure before commit leaves durable
state unchanged. `Forget` maps to `mutation::purge`, which removes revision text
and evidence while retaining a forgotten identity. An old receipt cannot recreate
that text. Supersession, resolution and relationship operations use the same
transaction boundary. The model's competing-successor bound applies to record
revisions. Ordinary Rust tests cover additive relationships and duplicate reuse.
Schema 28 stamps each new link with the mutation's time in the link's own
insert, inside that transaction, and adds read-only analytical views over the
committed rows, so it adds no modeled step or state. Schema 29's full-text key
is derived from a revision's own stored text and written by the statements that
insert the revision and its evidence, inside the same transaction, so ranking
reads committed rows and adds no modeled step or state either. Schema 30's read signal
is likewise views over the usage log and one read-only query inside the
record read's own transaction: a read writes nothing, so no model changes.

Schema 31 adds a second writer of a machine's record state: the person's
review, which any machine of the group may write for a record another machine
owns (`history/records/review.rs::review_record`). `Observe` is the reviewer
reading the record and stating the revision the person saw; `Review` is its
one PostgreSQL transaction, which takes the owner's record lock (the lock
`HistoryStore::write_records` takes for the owner's own `Commit` and `Forget`),
compares the stated revision with the record's, writes the review row, the
receipt and the owner's record revision, and commits. `Refuse` is that
transaction rejecting a stale or forgotten target and leaving nothing. A
review never changes a revision: a record reads as reviewed only while the row
names its current revision, so the owner's `Commit` ends every earlier review
without a step of its own. `EffectiveReviewNamesCurrentRevision` requires
every acknowledged review to name the revision that was current when it
committed, and `ForgottenHasNoReviews` that `Forget` leaves none: reviews
cascade from their revision rows, and `mutation::purge` deletes the ones that
name the forgotten record as the other record of a pair in the same
transaction. The model has one reviewer and one review; a review's receipt
uses the same `record_operations` row and transaction boundary as `Commit`, so
`CompleteReceipt` is not modeled again for it. A review with a pair (`holds`,
`both_hold`) writes both rows in that one transaction. Since schema 33 the
pair may be on two machines (a pair that may conflict); the review then takes
both owners' record locks, in machine order, before it reads either
record, so each row is written under its owner's lock as a one-machine review
writes its own, and neither owner's `Commit` or `Forget` interleaves. Forgetting a chat on the reviewer's machine deletes the
reviews that cite it inside that machine's forget transaction and increments
each owner's record revision. That transaction takes the forgetting
machine's machine lock, then the record locks of that machine and of every
such owner, in machine order (`forget.rs::lock_records`), so two forgets on two machines that each hold
the other's review evidence wait for one another and neither deadlocks
(`postgres_forgets_of_chats_cited_by_each_others_reviews_do_not_deadlock`).
The owners are read before the locks are held; a review citing the chat that
commits for another owner in between is seen by the delete, which rolls the
transaction back and starts it again with that owner locked, at most four
times before the forget is refused as a conflict. A review of a pair on two
machines takes its two locks in the same machine order. A record's `Forget`,
alone or with a chat that a record cites, also deletes the reviews naming
it on other machines and increments their record revisions; it takes those
machines' locks with its own in the same machine order before it changes
anything (`HistoryStore::forgetting`, `forget.rs::lock_records`), reads the
machines again once its own lock is held (a review that adds one holds that
lock), and starts over if they grew, so it waits for a review of the same
pair instead of deadlocking with it
(`postgres_a_forget_and_a_review_of_the_same_pair_on_two_machines_do_not_deadlock`).
These orderings are lock disciplines of one transaction and
are not modeled: `Records.tla` has one owner, and its `Forget` is unchanged.
The suggestions of schema 33 (`suggestions.rs`) are reads inside the saving
or queue transaction and write nothing, so they add no modeled step.
`IngestionForgetting` needs no change: purge still runs in one transaction.

`RecordsSplitReceipt` must violate `CompleteReceipt`,
`RecordsNoRevisionGuard` must violate `SingleSuccessor`, and
`RecordsReviewNoRevisionGuard` must violate
`EffectiveReviewNamesCurrentRevision`. Actual PostgreSQL
regressions in `history/records/tests.rs` and `concurrency_tests.rs` cover concurrent
retries, revision conflicts, group isolation and forgetting; `review_tests.rs`
covers a review racing the owner's revision over two connections, receipt
replay, pair atomicity and purge from both sides, and
`review_tests/generated.rs` checks generated interleavings of owner revisions,
reviews and forgets against a reference model. The model assumes
PostgreSQL transaction atomicity and record-lock serialization. It abstracts
payload digests, evidence meaning and storage durability.

### Record locks

`RecordLocks` checks how a machine's two locks divide its writers (schema
47). The machine lock (`history.rs::MACHINE_LOCK`) is held by ingestion from
its first statement to its commit (`IngestBegin`, `IngestCommit`:
`HistoryStore::ingest` through `write_bulk`), which for a very large source is
minutes. The record lock (`history/locks.rs::RECORD_LOCK`) is held by every
writer of the machine's records: `SaveBegin` maps to `write_records` in
`mutate_record`, `SaveVerify` to `records/evidence.rs::verify`, which reads the
cited message as committed and refuses a save whose chat is gone, and
`SaveCommit` to the evidence rows and receipt committing. A chat's forget
(`forget.rs`) takes both, the machine lock first (`ForgetBegin`,
`ForgetLockRecords`), and commits the tombstone, the chat's deletion and
`mutation::purge` of the records citing it at once (`ForgetCommit`).
`ForgottenHasNoEvidence` requires that a forget leaves no record citing the
chat, `EvidenceNamesCommittedVersion` that a save cites a version of the chat
that was committed, and `SavesWaitOnlyForRecordWriters` that a save waits for
no lock but the record lock; `AllFinish` checks under weak fairness that the
lock order (machine before record) leaves no cycle.
`RecordLocksMachineLock` takes the machine lock for a save, as `write` did
before schema 47, and must violate `SavesWaitOnlyForRecordWriters`: the save
waits for the whole ingestion. `RecordLocksForgetWithoutRecordLock` lets a
forget commit between a save's verification and its commit, and must violate
`ForgottenHasNoEvidence`.

The other writers follow the same discipline as lock order and are not
modeled separately: an extraction (`write_both`) holds both locks because
its checkpoint names the chat's ingested version (`RecordExtraction`); an
archive import and a retirement hold both, so a retirement's delete of the
machine, which deletes the record state row, waits for a record writer; a
review, a move and a record's own forget take record locks only, in machine
order, and an agent's review also takes the reviewer's record lock, since
its evidence is in the reviewer's chat, which that machine's forget deletes.
Derived caches of one chat (schema 51: an annotation, a chapter note, the
person's correction of an annotation, and chapter names and a summary) take
neither lock: they lock the chat's own row `FOR SHARE`
(`annotations::lock_chat`), check its fingerprint and write only rows of that
chat. Ingestion changing the chat and a forget deleting it need that row
exclusively, so they wait for the keep or the keep waits for them and finds
the chat changed or gone; the keep holds nothing either needs before it, so
no cycle is added, and nothing else on the machine waits for it. It adds no
modeled step.
Background annotation (schema 52) writes the same caches the same way. Its
mark of a chat being sent (`annotation_inflight`) is an insert guarded by
the chat row and its tombstone, its removal a delete of that row alone, and
recovery at startup one transaction that records each leftover mark as a
failed annotation for the fingerprint it names (only while the chat still
has it) and deletes the marks; none takes a machine, record or group lock.
A failure between the mark and the requests, or between a kept annotation
and the mark's removal, leaves a mark that recovery turns into a failure
(or into nothing, when the annotation was kept), never a resend. The
pause, approval and exclusion rows are one-row writes the worker reads
before each run. None of this orders canonical commits, publication or
certification, so it adds no modeled step.
A transaction takes at most one machine lock, its own, before any record
lock, and the group's advisory lock last. Ingestion's statements after its
chat write take the group lock for the project lookup, as a record write's
do; that lock is held from the end of the chat write to commit only. The
PostgreSQL regressions in `history/records/lock_tests.rs` hold a long
ingestion while a save, revision, review and record forget finish, hold a
save while a chat's forget and a retirement wait, and hold a forget while a
save and an agent's review wait and then find the chat gone. The model
abstracts the chat into a version number and has one save, one ingestion
and one forget.

### Extraction checkpoints

`RecordExtraction` bounds two explicit reviews and two source versions. `Read`
represents `HistoryStore::extraction_checkpoint` followed by the caller's review.
`Refresh` changes canonical chat history. `Commit` maps to the single
transaction, holding the machine row lock and then the record lock
(`HistoryStore::write_both`), in `history/records/extraction.rs::extract_records`. It compares the
source fingerprint, applies all reviewed candidates, saves the checkpoint and
receipt, and increments the record revision before committing.

A retry returns the saved digest-bound receipt before examining a later source
version. Aborted transactions and repeated receipts stutter in this model.
`CheckpointHasRecords` prevents coverage from preceding its batch,
`RecordsHaveReceipts` checks atomic receipts, and `ReviewedVersionCommitted`
requires the reviewed version at commit. A later source refresh is permitted.
The early-checkpoint and stale-source mutations violate their named invariants.
Actual PostgreSQL extraction tests exercise current-history checks, immutable
retries and checkpoints. Semantic review quality, fingerprint collision resistance
and power-loss durability remain outside the model.

## Retired protocol mappings

The removed models described operations eliminated from the product. Their
replacement contracts remain explicit in the current suite.

| Retired models | Current boundary |
| --- | --- |
| `FleetJobs` | Dashboard fleet requests and their unused job-admission API were removed. Developer orchestration stays in `tools/fleet.sh` and `mash-fleet`; local supervisor action receipts remain covered by `ServiceControl`. |
| `Publication`, `BackfillOrdering`, `BackfillReceipts`, `BackfillTarget`, `SyncTransfer`, `ProgressiveBackfill` | `SourceIngestion` and `RejectedSourceDelivery` cover the sealed source queue, machine-scoped sequence and atomic receipts. `SourceCoverage` covers completed scan scope. |
| `NativeSilver` | `SourceIngestion` and `IngestionForgetting` cover digest-bound retries, commit visibility and tombstone dominance. |
| `RetryViews` | `SourceIngestionChangedRetry` rejects altered retries. `ServiceViewsLostDeletion` checks retained canonical membership before certification. |
| `SharedRecords`, `RecallBackfill` | Memory operations commit directly in PostgreSQL under `Records` and `RecordExtraction`. |
| `LocalWriter`, `LocalGold`, `LocalUpgrade`, `SilverMigration` | The local canonical SQLite lifecycle was removed. Service ingestion, replay and source readiness have their own models and backend regressions. Operator-only historical conversion has separate acceptance. |
| `SystemdCutover`, `LegacyActivation` | SQLite history/receipt-directory retirement was removed. `ServiceActivation` retains the pending-marker and forward-recovery contract. |
| `PublishFairness` | `MutationAdmission` covers FIFO admission, bounded capacity and worker ownership after disconnect. |
| `SharedViews` | Renamed `ServiceViews`, with PostgreSQL source mappings and explicit lost-deletion coverage. |

## Known-flake queue retry

`QueueFlakeRetry` bounds two concurrent waiters and one change between two
source heads for one PR.
`Observe` represents the authenticated queue/source snapshot in
`tools/merge-queue.sh::command_wait` and the complete failed-check, job, run,
step and log classification in `tools/queue_flake_retry.py`. `known` abstracts
those checks; it does not establish that a text signature is transient.
`Claim` is the atomic receipt-directory creation after source revalidation.
The directory and decision are synced before `StartRecord` invokes Beads.
Crashing before that sync can only lose an unused claim; the model collapses
those writes into the successful `Claim` boundary, without granting liveness.
`BeadsCommit` and `Acknowledge` are separate: an ambiguous reply can leave an
actual note without permitting an enqueue. `Acknowledge` includes the synced
recorded marker, which must precede the mutation. `Crash` also covers a failed note
write, interruption before the recorded marker, and a lost enqueue reply.
Every later invocation still finds the claim and refuses its source's retry.

`Enqueue` represents the single guarded `enqueuePullRequest` mutation in
`enter`, with GitHub enforcing `expectedHeadOid` at acceptance. Its historical
event records the accepted source, whether classified evidence was known,
and whether Beads had committed. A source change after acceptance is allowed;
the old failure cannot authorize acceptance for that changed source. Queue
execution, CI correctness and merging are external and add no delivery or
liveness guarantee. The model assumes atomic directory creation, retention
after the successful sync boundary, and truthful authenticated GitHub replies;
it does not prove filesystem power-loss behavior or Beads implementation.

The five mutations remove exclusive claiming, lose a claim on crash, admit
unknown evidence, enqueue before recording, or omit the source guard. They
must violate their specifically named invariants. Python tests cover the
corresponding command/receipt boundaries and uncertain Beads outcomes; TLC
checks only the bounded interleavings. A failed operation may consume the
retry without ever enqueueing, intentionally.

## Maintaining the models

Match actions to actual transaction, lock and awaited I/O boundaries. Document
assumptions, bounds, source mappings and exclusions whenever behavior changes.
Keep expected counterexamples named and specific. Parse errors, timeouts and
unrelated invariant failures must fail validation.

Run `just protocol-check` for protocol changes. Add corresponding Rust boundary
or fault-injection regressions before claiming implementation coverage. A passing
bounded model establishes only its stated abstraction. Record discovered gaps
with a reproducing trace and preserve that trace when fixing the implementation.

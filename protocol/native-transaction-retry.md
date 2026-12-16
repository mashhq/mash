# Native PostgreSQL transaction retry

`NativeTransactionRetry` checks one history-changing `CommitSource` call through
`HistoryStore::ingest`, with at most eight attempts after machine admission and
one competing caller on the same machine. Its prepared source and preceding
staging commands are abstracted into the initial state. The modeled command
advances one normalized sequence step and one history revision. The machine
identity is fixed. The upload's installation, sequence and digest stay identical
across attempts. A competing caller can commit the same operation or conflicting
bytes before admission or between attempts.

The positive configuration checks native commit and rollback boundaries,
receipt reuse, unchanged operation identity, the attempt cap and terminal
handling of excluded errors. Six negative configurations independently change
one of those application decisions.

## Source mapping

Paths beginning `history` or `store` are relative to `crates/mash-history/src/`,
and those beginning `shared` to `crates/mash-protocol/src/`.

| Model boundary | Implementation |
| --- | --- |
| Fixed `Original` request | `HistoryStore::ingest` borrows the same `Identity` and validated `Upload` throughout its loop. `accept` derives the operation ID from installation and sequence. |
| `BeginAttempt` | `history.rs::HistoryStore::write` opens a native transaction and acquires the machine row with `FOR NO KEY UPDATE`. `ingest` increments its attempt count after admission succeeds. |
| `AdmissionFailure` | A failed `write` returns directly through `?`. Its error never enters the retry branch. |
| `Accept` | `history/ingestion.rs::accept` rereads installation, sequence and revision after admission. A matching digest returns the stored receipt. Conflicting bytes return an error. A new command stages canonical changes, projection, revision, sequence and receipt in the same transaction. |
| `AcceptFailure` | `history.rs::database` attaches the private typed `TransactionAbort::Deadlock` marker only for native SQLSTATE `40P01`. Other errors retain their existing public error information. |
| `Rollback` | `ingest` awaits rollback of the complete outer transaction on every `accept` error. `CommitSource` has an inner savepoint in `history/ingestion/rejection.rs`, so a failed inner operation still requires this outer rollback. |
| `Retry` | The retry branch requires the typed deadlock marker, successful rollback and fewer than `MAX_TRANSACTION_ATTEMPTS`, currently eight total attempts. It awaits a bounded randomized delay. The next iteration repeats validation, machine admission and all receipt checks. After admission and before `accept`, a replay takes `SHARE ROW EXCLUSIVE` on `mash.chats` (`serialize_chat_writers`), which conflicts with every other transaction's chat writes, so it waits for chat writers in flight and then runs alone among them; a first attempt never takes it. A failure to take it is an `AcceptFailure`. |
| `RollbackFailure`, `Stop` | A rollback error returns immediately. Other accept errors and an exhausted deadlock budget return an error after rollback. |
| `Commit`, `CommitUnknown`, `CommitDeadlock` | `transaction.commit()` is outside the retry branch. Every error from this boundary returns directly, including a native `40P01` and a connection error with an uncertain durable outcome. |
| `PeerCommit` | A different invocation may acquire the machine lock and atomically commit while the first caller has released it between attempts. Existing concurrent-receipt regressions exercise this boundary. |

`TransactionAbort` lives in `crates/mash-model/src/error.rs`. Its private
`AppError` field is skipped during serialization and deserialization. The retry
decision therefore uses local native-database evidence. The public `retryable`
flag also covers connection, pool and other database failures and is excluded
from this automatic retry decision.

The awaited delay follows the complete outer rollback and holds no database
transaction or database lock. The seven retry delays use equal jitter with
configured ranges of 50–100, 100–200, 200–400, 400–800, 800–1,600,
1,000–2,000 and 1,000–2,000 milliseconds. Their configured upper bounds total
7.1 seconds within one invocation. Failure to obtain random bytes uses that
attempt's upper bound. Scheduler and runtime load can extend the
elapsed wait. The model abstracts these finite waits as stuttering in the
unlocked states between `Rollback` and the next `BeginAttempt`. `PeerCommit`
already permits a competing request to commit in that interval. The delay adds
no durable state or acknowledgement boundary. The model actions retain their
boundaries, and every configuration sets `MaxAttempts` to eight. The
termination property assumes both native
I/O and the finite timer eventually complete. It does not establish progress
under an arbitrary number of contending writers.

The shared store's node lock surrounds `history.ingest` and subsequent search
refresh in `store/ingestion.rs`. Qdrant writes and event delivery
occur outside the retry loop. The model ends at the canonical receipt boundary.
Search certification retains its separate protocol models.

## Native database assumptions

The model folds the metadata projection into its canonical data abstraction.
Canonical data, receipt, sequence and revision form one native committed state.
`Commit` publishes that state
atomically. `Rollback` discards every uncommitted effect. The model checks the
application's decisions around those assumptions. PostgreSQL recommends
restarting the complete transaction when retrying a deadlock, including the
logic that chooses statements and their values.
[PostgreSQL transaction retry](https://www.postgresql.org/docs/19/mvcc-serialization-failure-handling.html)

The competing operation is represented by one atomic `PeerCommit`. It is
disabled while the modeled caller holds its machine lock. A lock cycle inside
PostgreSQL is an external source of `AcceptFailure`: chat writers that each
hold a chat write and wait for one another form a cycle, and PostgreSQL ends
one of them with `40P01`. The replay and its lock on `mash.chats` are the
general safeguard for that, whatever closes the cycle. The model abstracts
PostgreSQL's victim selection and lock acquisition.

The one cycle that has been observed is historical. Through 0.4.2 the
projection was a TimescaleDB hypertable, and the first insert for a new week
created a chunk: one writer then waited for `SHARE ROW EXCLUSIVE` on
`mash.chats` to attach the chunk's foreign key while another waited for the
lock on the hypertable that the first held. In schema 23 the projection is
one ordinary table and nothing is created at write time, so that cause is
gone. This does not show that chat writers can no longer deadlock, and the
replay is kept.

`CommitUnknown` includes both persisted and unpersisted outcomes after a lost
response. Neither permits an automatic retry within this invocation. A later
explicit client retry can recover a stored receipt through the existing
`SourceIngestion` contract. Admission and rollback failures abstract eventual
connection cleanup and terminate the invocation.

## Properties and deliberate mutations

- `ImmutableRequest` keeps installation, sequence and digest fixed.
- `AttemptsBounded` caps accepted transaction attempts at eight.
- `RetriesUseConfirmedAcceptAbort` excludes generic retryable errors and all
  failures outside `accept`.
- `RetriesStartAfterRollback` requires a completed outer rollback, released
  machine lock and discarded private state before another attempt.
- `AtomicNativeCommit` and `AtMostOnce` keep history, receipt, sequence and
  revision consistent across native commits and replay.
- `ReplayUsesCommittedReceipt` and `AcknowledgedReceipt` preserve the original
  receipt when a competing request already committed.
- `EventuallyTerminates` requires a finite outcome under weak fairness of
  modeled operation steps. It assumes awaited native operations eventually
  finish. It makes no successful-completion guarantee under continuing
  contention.

`NativeTransactionRetryOtherErrors` admits generic accept errors and admission
or rollback failures into retry. `NativeTransactionRetryCommitError` admits
COMMIT failures. Both violate `RetriesUseConfirmedAcceptAbort`.

`NativeTransactionRetryNoRollback` begins another attempt before the outer
rollback and violates `RetriesStartAfterRollback`.
`NativeTransactionRetryChangedIdentity` changes the operation and digest
between attempts and violates `ImmutableRequest`.
`NativeTransactionRetryNoLimit` permits one extra attempt and violates
`AttemptsBounded`.
`NativeTransactionRetryChangedReceipt` substitutes a different revision for a
stored replay receipt and violates `ReplayUsesCommittedReceipt`.

The deliberate mutations describe broken decisions in the abstraction.
PostgreSQL transaction atomicity and constraint enforcement remain assumptions.

## Implementation evidence and bounds

`postgres_concurrent_machine_commits_preserve_receipts_and_replay_deadlocks`
in `history/tests/machine_concurrency.rs` is the current regression. It runs
three parts against a fresh database, and none of them now depends on a
native deadlock occurring:

- `machine_concurrency/crowded.rs` holds ten independent groups together
  after their chat writes, behind a test-only trigger and advisory lock, then
  releases them. Its 12-connection pool leaves two connections for the gate
  and observation. Every transaction must finish within 30 seconds. It checks
  each committed receipt, exact receipt replay, canonical message identity,
  content and timestamp, and projection parity.
- `concurrent_commits` gates two machines of one group so that each holds its
  chat write while the other proceeds. Both must commit; it checks both
  receipts, receipt replay, canonical rows and the projection, then that
  forgetting one machine's chat leaves the other's.
- `machine_concurrency/retries.rs` injects failures with a test-only trigger.
  Injected precommit `40P01` reaches eight attempts. Injected `40001`, `08006`
  and deferred COMMIT `40P01` each reach one. A PostgreSQL sequence
  independently counts attempts across rollback, and each failure preserves
  the staged source, delivery sequence, receipts and canonical state. The same
  upload succeeds after removing the fault and replays its receipt. A separate
  trigger aborts the first seven transactions and permits the eighth. That
  trigger also fails the upload unless the first attempt holds no
  `SHARE ROW EXCLUSIVE` lock on chats and every replay does. That case checks
  eighth-attempt success, exact receipt replay and a single canonical message
  with matching projection.

`history/ingestion/concurrency_tests.rs` checks matching concurrent receipt
reuse, changed-command rejection and machine/group isolation.

With the single table, one run of the database tests in parallel on a fresh
database recorded no `40P01`. The same run against a weekly-partitioned
candidate for the table, which created storage at write time, recorded 56.
That is one run on one host: it supports removing the cause above and is not
evidence that deadlocks cannot occur.

The retry policy itself was sized on releases through 0.4.2, against the
chunk-creation cycle. That regression, then `chunk_concurrency.rs`, reproduced
the deadlock between two ordinary ingestion transactions on independent
machines: the pre-fix run returned native `40P01`, and PostgreSQL's log
recorded one writer waiting for SHARE ROW EXCLUSIVE on chats and the other
waiting for SHARE UPDATE EXCLUSIVE on the analytics hypertable. An earlier
six-writer cohort reproduced exhaustion of three immediate attempts. A
subsequent three-attempt policy with 100- and 200-millisecond delays still
exhausted under the parallel Linux CLI suite, which led to the eight-attempt
budget and randomized delays. That policy alone still failed about one run in
ten: twenty repetitions of the ten-writer cohort on the pinned TimescaleDB
image recorded 315 deadlocks and two cohorts that did not finish within 30
seconds, and the parallel CLI suite exhausted eight attempts in the merge
queue. Replays were then serialized among chat writers, after which forty
repetitions passed. The model's actions are unchanged: the lock is acquired
and released inside one attempt's transaction, and the delay still holds
nothing. Trusted deadlock errors also include the ingestion phase and
transaction attempt to distinguish admission, accept exhaustion, rollback and
COMMIT failures.

`native_transaction_abort_never_survives_error_json` checks the typed marker's
wire exclusion, including forged incoming JSON. The regression matrix injects
SQLSTATE failures. Actual connection loss during COMMIT, admission and rollback
failure have source-mapped terminal branches and remain outside that matrix.

This model covers one operation and one competing committed receipt. It
abstracts payload contents, source reconciliation, typed rejected-source
receipts, more than eight attempts, multiple machines' lock graphs, backoff
timing, process cancellation,
power-loss durability and failover. Those require separate source and service
checks. Passing TLC establishes the bounded model properties.

```bash
agent-test bash protocol/check.sh NativeTransactionRetry
just protocol-check
```

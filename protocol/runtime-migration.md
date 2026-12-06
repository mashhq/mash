# PostgreSQL runtime migration fencing

`RuntimeMigration` checks the schema-17 to schema-18 writer transition. It
models two retained old pool connections, one current runtime operation and
one migration attempt on a single machine. Each writer has at most one
transaction. The checked properties concern admission, statement rejection
and committed state across the migration.

## Source mapping

Paths beginning `history` are relative to `crates/mash-sync/src/`.

| Model boundary | Implementation |
| --- | --- |
| Fixed `CompiledSchema` | `history.rs::HistoryStore::open` installs `mash.writer_schema` through `after_connect`, using the build's embedded `schema_version()`. Existing old connections retain their previous or absent setting. |
| `Begin` | `HistoryStore::write` begins a PostgreSQL transaction. The current store becomes available after its startup migration succeeds. |
| `AcquireTable` | `SELECT ... FROM mash.machines ... FOR UPDATE` acquires the machine-table lock before machine-row admission. |
| `Admit` | The same query obtains the machine row lock. Its transaction retains the table and row locks. |
| `Stage` | Earlier writes within a canonical mutation remain transaction-local. A memory or receipt operation can touch other relations before its final guarded machine update. |
| `GuardedStatement` | Migration 18's `mash.require_current_writer` compares the session marker with literal `18`. Its statement triggers cover INSERT, UPDATE, DELETE and TRUNCATE on machines, chats and messages. A mismatch raises `MSH01`. |
| `Commit` | The native transaction commits canonical changes, applicable receipts, revisions and the current writer's metadata projection together. |
| `Rollback` | A database error, cancellation or connection closure discards uncommitted changes and releases its locks. |
| `RequestMigration`, `AcquireMigration` | The first statement of `18_message_analytics.sql` requests `EXCLUSIVE` on machines and waits for existing conflicting holders. |
| `PrepareMigration` | The migration creates and backfills the projection inside its transaction. The subsequent chats/messages locks and additional DDL are abstracted within this phase. |
| `CommitMigration` | SQLx's native migration transaction publishes the schema ledger, projection and statement triggers atomically. |
| `RollbackMigration` | A failed migration leaves schema 17 and its committed history in place. |

The model represents an absent old connection marker with the value 17. Both
produce the same mismatch against the installed literal-18 guard. The marker
comes from the compiled migration set and stays fixed for each modeled
connection. Database-owner SQL that deliberately changes this marker or
disables triggers is outside the runtime compatibility contract.

`HistoryStore::admit` uses an autocommit machine INSERT. PostgreSQL acquires a
conflicting table lock and runs the same statement guard for that command.
This shorter admission path is covered by the same native mechanisms, while
the model explicitly expands the machine-row-locked history path. Analytical
authorization context writes have their separate `AnalyticsAuthorization`
model.

## Lock and failure boundaries

PostgreSQL acquires ROW SHARE for SELECT FOR UPDATE and ROW EXCLUSIVE for
ordinary writes. Both conflict with the migration's EXCLUSIVE mode. A
transaction waiting for a machine row can already hold ROW SHARE, so the
migration also waits for that transaction. The model retains the table lock
until commit or rollback and separates it from the row lock. [PostgreSQL
locking](https://www.postgresql.org/docs/17/explicit-locking.html)

An old transaction that has only begun holds no conflicting machine-table
lock. Its later request can wait behind the migration. Once the migration
commits, its next guarded statement observes the installed guard and fails.
Starting another transaction on the retained old pool connection has the same
result. Statement triggers run even when the statement would affect zero
rows. [PostgreSQL statement triggers](https://www.postgresql.org/docs/17/sql-createtrigger.html)

An already admitted transaction completes or rolls back before migration
acquires EXCLUSIVE. `PrepareMigration` therefore copies the completed
canonical state. Requests made behind the migration wait until its commit or
rollback. The model assumes PostgreSQL's native lock manager and transactional
DDL behavior. It makes no progress or starvation claim. [PostgreSQL LOCK](https://www.postgresql.org/docs/17/sql-lock.html)

`Stage` deliberately permits earlier transaction-local work before a guarded
statement. Rejection retains the failed transaction's locks until `Rollback`,
and publishes no canonical state or receipt. Atomic rollback and commit are
PostgreSQL assumptions encoded directly in those actions. The model checks
the application ordering around these boundaries. It does not derive database
atomicity from smaller storage actions.

## Properties and deliberate mutations

The positive configuration checks the following bounded properties.

- `MigrationWaitsForWriters` requires the conflicting machine-table holders
  to drain before migration preparation.
- `RowLockOwnsTableLock` preserves the table lock through machine-row ownership.
- `NoSupersededCommit` rejects an old writer's commit under schema 18.
- `NoSupersededStatement` requires the old writer's guarded statement to fail
  before it reaches the commit-ready phase under schema 18.
- `AdmittedOldFinishesBeforeMigration` permits a schema-17-admitted operation
  to finish before migration publication.
- `AtomicWriter` keeps canonical batches and receipts together and excludes
  transaction-local changes from durable state.
- `AtomicMigration` publishes the schema and backfilled projection together.
- `CompleteProjection` requires the projection to equal committed canonical
  batches whenever schema 18 is installed.
- `CurrentWriterAccepted` checks that the current marker passes the guard.

`RuntimeMigrationNoGuard` removes the statement check. An old connection can
then write after migration publication and violate `NoSupersededCommit`.
`RuntimeMigrationNoDrain` removes the requirement to drain conflicting
machine-table holders. Migration can proceed while an old writer holds that
lock and violates `MigrationWaitsForWriters`. This mutation targets the first
machine-table lock. It does not model all the other DDL lock conflicts or
claim a complete schedule for an alternative migration.

## Implementation evidence and limits

The disposable PostgreSQL regression
`postgres_hypercore_migration_checks_installation_and_backfills_atomically`
in `history/tests/hypercore_migrations.rs` exercises the actual migration. Its
`upgrade_after_admitted_writer` helper waits for an ungranted ExclusiveLock in
`pg_locks`, permits the old admitted writer to change metadata and commit, and
checks that the backfill includes those changes. A transaction begun before
migration stages a payload update afterward, then fails its guarded chat
deletion. Its rollback restores the payload. A retained unmarked pool also
fails a later machine update. The same regression checks migration rollback
and exact projection backfill.
The current-writer replacement checks live in
`history/tests/hypercore.rs`.

The model abstracts each successful canonical mutation into one immutable
batch identifier and receipt. Projection backfill is a set copy. Payload
parsing, schema column values, automatic columnstore policy execution,
compression, foreign keys, authentication, machine deletion and search
certification have separate checks. It does not cover savepoint-based recovery
from the guard, multiple migrations, hostile administrator SQL, transaction
poolers that change session settings, power loss or failover.

TLC establishes the stated properties for the finite state machine. Actual
PostgreSQL regressions remain necessary to check trigger visibility, connection
initialization and lock behavior at the corresponding source boundaries.

Run the model and both named counterexamples through the existing runner.

```bash
agent-test bash protocol/check.sh RuntimeMigration
```

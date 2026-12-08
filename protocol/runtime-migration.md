# PostgreSQL runtime migration fencing

`RuntimeMigration` checks a native PostgreSQL writer transition with two
retained old pool connections, one current runtime operation and one migration
attempt on a single machine. Each writer has at most one transaction. The
checked properties concern admission, statement rejection and committed state
across the migration.

| Configuration | Transition | Projection behavior |
| --- | --- | --- |
| `RuntimeMigration` | Schema 17 to 18 | The migration creates and backfills the projection. Earlier writers have no projection to maintain. |
| `RuntimeMigrationViewUpdate` | Schema 18 to 19 | Earlier and current writers maintain the existing projection. The migration replaces the analytical view and writer guard while retaining projection data. |

`PreviousSchema` and `CurrentSchema` select the connection markers and schema
ledger values. `ExistingProjection` selects the two source behaviors above.
The schema-19 configuration maps to `19_analytics_payload_lookup.sql` and its
native PostgreSQL upgrade regression.

Schema 19 to 20 (`20_chat_parent_index.sql`) is a further instance of
`RuntimeMigrationViewUpdate` with the markers one higher, and has no
configuration of its own. It takes the same first lock on machines, adds an
index on chats and an `ANALYZE` in place of the view replacement, and installs
the literal-20 guard in that transaction. No writer behavior changes: earlier
and current writers maintain the same rows, and PostgreSQL maintains the index.
`postgres_chat_parent_index_migration_preserves_listing_and_fences_schema19_writers`
in `history/tests/chat_parent_index.rs` checks rollback of a failed attempt, the
unchanged chat listing, `MSH01` on a retained marker-19 connection and a guarded
write by the current build.

Schema 20 to 21 (`21_derived_tool_durations.sql`) is another instance of
`RuntimeMigrationViewUpdate` with no configuration of its own. After the same
first lock on machines it widens two `CHECK` constraints on
`mash.tool_activity` in place of the view replacement and installs the
literal-21 guard in that transaction. It rewrites no row. The current writer
stores `derived` durations that schema 20 refuses, which is a derivation
inside the existing chat transaction and adds no interleaving: ordering,
admission and the guard are unchanged, so the model is unchanged.
`postgres_tool_duration_migration_preserves_rows_and_fences_schema20_writers`
in `history/tests/tool_duration_migration.rs` checks that schema 20 refuses the
new vocabulary, rollback of a failed attempt, unchanged history and tool rows,
`MSH01` on a retained marker-20 connection and a guarded write by the current
build.

Schema 21 to 22 (`22_tool_endpoint_times.sql`) is again
`RuntimeMigrationViewUpdate` with no configuration of its own. After the same
first lock on machines it adds four nullable columns to `mash.tool_activity`
(each row's call and result message timestamp and turn), fills them for the
rows already stored with one `UPDATE` joined to `mash.messages`, replaces the
`mash_analytics_v1.tool_calls` view to expose them and installs the literal-22
guard, all in that transaction. The fill corresponds to the backfill inside
`PrepareMigration` of the schema-18 configuration, on a table the statement
guard does not cover: writers are drained by the machines lock before it runs
and admitted after it commits, so no writer sees a row without its columns and
no interleaving is added. The current writer stores the four values with each
tool row it derives, inside the existing chat transaction, where the row was
already deleted and rewritten whenever its chat's messages changed. Ordering,
admission, the guard and what a commit publishes are unchanged, so the model
is unchanged. A schema-21 build cannot write after the migration (`MSH01`), so
it cannot store a row without them.
`postgres_tool_endpoint_migration_fills_stored_rows_and_fences_schema21_writers`
in `history/tests/tool_endpoint_migration.rs` checks rollback of a failed
attempt, unchanged history and earlier tool columns, the filled values against
the chat's messages, the replaced view, `MSH01` on a retained marker-21
connection, a guarded write by the current build that stores the same values,
and a repeated start.

## Source mapping

Paths beginning `history` are relative to `crates/mash-sync/src/`.

| Model boundary | Implementation |
| --- | --- |
| Fixed `CompiledSchema` | `history.rs::HistoryStore::open` installs `mash.writer_schema` through `after_connect`, using the build's embedded `schema_version()`. Existing old connections retain their previous or absent setting. |
| `Begin` | `HistoryStore::write` begins a PostgreSQL transaction. The current store becomes available after its startup migration succeeds. |
| `AcquireTable` | `SELECT ... FROM mash.machines ... FOR UPDATE` acquires the machine-table lock before machine-row admission. |
| `Admit` | The same query obtains the machine row lock. Its transaction retains the table and row locks. |
| `Stage` | Earlier writes within a canonical mutation remain transaction-local. A memory or receipt operation can touch other relations before its final guarded machine update. |
| `GuardedStatement` | `mash.require_current_writer` compares the session marker with the installed build's literal schema. Migration 18 installs `18`. Migrations 19 to 22 replace it with their own versions. Its statement triggers cover INSERT, UPDATE, DELETE and TRUNCATE on machines, chats and messages. A mismatch raises `MSH01`. |
| `Commit` | The native transaction commits canonical changes, applicable receipts and revisions together. Schema-17 writers have no projection. Schema-18 and schema-19 writers maintain it in that same transaction. |
| `Rollback` | A database error, cancellation or connection closure discards uncommitted changes and releases its locks. |
| `RequestMigration`, `AcquireMigration` | The first statements of `18_message_analytics.sql` and `19_analytics_payload_lookup.sql` request `EXCLUSIVE` on machines and wait for existing conflicting holders. |
| `PrepareMigration` | Migration 18 creates and backfills the projection inside its transaction. Its subsequent chats/messages locks and additional DDL are abstracted within this phase. Migration 19 prepares the replacement view and guard with the existing projection intact. |
| `CommitMigration` | SQLx's native migration transaction publishes the schema ledger, view and statement guard atomically. Migration 18 also publishes its backfilled projection. Migration 19 retains the projection already maintained by its writers. |
| `RollbackMigration` | A failed migration leaves the preceding schema, committed history and existing projection in place. |

In the schema-17 configuration, an absent old connection marker is represented
by 17. Both produce the same mismatch against the installed literal-18 guard.
The schema-18 configuration models the retained marker 18 directly. The marker
comes from the compiled migration set and stays fixed for each modeled
connection. Database-owner SQL that deliberately changes this marker or
disables triggers is outside the runtime compatibility contract. The model
assumes the migration installs the guard literal matching `CurrentSchema`.
The actual migration regression must verify this against the build's embedded
maximum migration version.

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
acquires EXCLUSIVE. Migration 18 therefore backfills the completed canonical
state. Migration 19 retains the matching projection committed by each admitted
schema-18 writer. Requests made behind the migration wait until its commit or
rollback. The model assumes PostgreSQL's native lock manager and transactional
DDL behavior. Analytical readers can delay view replacement through their
ordinary relation locks. The model makes no progress or starvation claim.
[PostgreSQL LOCK](https://www.postgresql.org/docs/17/sql-lock.html)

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
- `NoSupersededCommit` rejects an old writer's commit under the new schema.
- `NoSupersededStatement` requires the old writer's guarded statement to fail
  before it reaches the commit-ready phase under the new schema.
- `AdmittedOldFinishesBeforeMigration` permits an operation admitted under the
  preceding schema to finish before migration publication.
- `AtomicWriter` keeps canonical batches and receipts together and excludes
  transaction-local changes from durable state.
- `AtomicMigration` publishes the new schema at migration commit and keeps
  projection creation within that commit for the schema-17 transition.
- `CompleteProjection` requires the projection to equal committed canonical
  batches whenever it exists, including before the schema-19 view update.
- `CurrentWriterAccepted` checks that the current marker passes the guard.

`RuntimeMigrationNoGuard` and `RuntimeMigrationViewNoGuard` remove the statement
check for their respective transitions. An old connection can then write after
migration publication and violate `NoSupersededCommit`. The schema-18 writer
still maintains the projection in that counterexample.

`RuntimeMigrationNoDrain` and `RuntimeMigrationViewNoDrain` remove the requirement
to drain conflicting machine-table holders. Migration can proceed while an
old writer holds that lock and violates `MigrationWaitsForWriters`. These
mutations target the first machine-table lock. They do not model all the other
DDL lock conflicts or claim a complete schedule for an alternative migration.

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

`19_analytics_payload_lookup.sql` retains the projection while replacing the
protected payload view and the guard literal. The
`postgres_analytics_payload_lookup_migration_preserves_fencing_and_rollback`
regression in `history/tests/payload_lookup_migrations.rs` starts with compressed
projection data. It rolls back a failed migration, verifies the private inner
view was removed, and compares the previous view, guard, ledger and projection.
It also waits for the migration's pending
EXCLUSIVE lock, commits an admitted marker-18 correction, and checks canonical
and projection parity after upgrade. A retained marker-18 connection must fail
with `MSH01`. A transaction begun before migration stages a payload change,
hits the new guard, rolls back, and must preserve the admitted correction.
The current runtime then performs a guarded retirement. Both model
configurations and their expected counterexamples pass TLC. The selected
schema-19 definition has a private security-barrier metadata view and an outer
view with masked scalar payload lookups. Its upgrade and protected-reader
regressions passed in a nine-case PostgreSQL gate. The reader checks cover
private-view and raw-table denial, ownership and barrier settings, hostile
content predicates, tombstones, masking, missing payloads and metadata-only
column pruning. The model's migration boundary covers the atomic view
replacement, writer drain and guard publication. SQL authorization and planner
behavior are covered by the backend regressions.

The model abstracts each successful canonical mutation into one immutable
batch identifier and receipt. Projection backfill is a set copy in the
schema-17 configuration. The schema-18 configuration preserves the existing
projection without a backfill action. Payload parsing, schema column values,
automatic columnstore policy execution,
compression, foreign keys, authentication, machine deletion and search
certification have separate checks. It does not cover savepoint-based recovery
from the guard, sequential or competing migrations in one run, hostile
administrator SQL, transaction poolers that change session settings, power loss
or failover.

TLC establishes the stated properties for the finite state machine. Actual
PostgreSQL regressions remain necessary to check trigger visibility, connection
initialization and lock behavior at the corresponding source boundaries.

Run both configurations and their named counterexamples through the existing
runner.

```bash
agent-test bash protocol/check.sh RuntimeMigration
```

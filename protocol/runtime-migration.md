# PostgreSQL runtime migration fencing

`RuntimeMigration` checks a native PostgreSQL writer transition with two
retained old pool connections, one current runtime operation and one migration
attempt on a single machine. Each writer has at most one transaction. The
checked properties concern admission, statement rejection and committed state
across the migration.

**Status.** The transitions below, schema 17 to 18 through 21 to 22, are the
runtime migrations that releases through 0.4.2 applied to a live history
database, and this note records them in the present tense of those releases.
The numbered migration files it names (`18_message_analytics.sql` through
`22_tool_endpoint_times.sql`) were theirs and are no longer in the tree.
The current build performs none of them: it creates its schema in one step, a
single migration at schema 23 (`crates/mash-history/migrations/23_history.sql`),
on a database with no earlier schema, and
refuses a database whose ledger records an earlier one untouched
(`history/earlier.rs`), so no writer of an earlier schema can hold a
connection to a database it migrates. What it keeps is the fencing mechanism
the model checks: `HistoryStore::open` still marks each connection with the
build's schema, and `mash.require_current_writer` still rejects a statement
whose marker is not the installed literal, now `23`. The model and its
configurations are unchanged and remain the specification for the next
in-place migration after schema 23. [Current evidence](#implementation-evidence-and-limits)

| Configuration | Transition | Projection behavior |
| --- | --- | --- |
| `RuntimeMigration` | Schema 17 to 18 | The migration creates and backfills the projection. Earlier writers have no projection to maintain. |
| `RuntimeMigrationViewUpdate` | Schema 18 to 19 | Earlier and current writers maintain the existing projection. The migration replaces the analytical view and writer guard while retaining projection data. |

`PreviousSchema` and `CurrentSchema` select the connection markers and schema
ledger values. `ExistingProjection` selects the two source behaviors above.
The schema-19 configuration maps to `19_analytics_payload_lookup.sql`.

Schema 19 to 20 (`20_chat_parent_index.sql`) is a further instance of
`RuntimeMigrationViewUpdate` with the markers one higher, and has no
configuration of its own. It takes the same first lock on machines, adds an
index on chats and an `ANALYZE` in place of the view replacement, and installs
the literal-20 guard in that transaction. No writer behavior changes: earlier
and current writers maintain the same rows, and PostgreSQL maintains the index.

Schema 20 to 21 (`21_derived_tool_durations.sql`) is another instance of
`RuntimeMigrationViewUpdate` with no configuration of its own. After the same
first lock on machines it widens two `CHECK` constraints on
`mash.tool_activity` in place of the view replacement and installs the
literal-21 guard in that transaction. It rewrites no row. The current writer
stores `derived` durations that schema 20 refuses, which is a derivation
inside the existing chat transaction and adds no interleaving: ordering,
admission and the guard are unchanged, so the model is unchanged.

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

Each of these transitions had a disposable-PostgreSQL regression in releases
through 0.4.2, which checked rollback of a failed attempt, unchanged rows,
`MSH01` on a retained connection of the earlier marker and a guarded write by
the then-current build. Those regressions were removed with the migrations
they ran.

## Source mapping

Paths beginning `history` are relative to `crates/mash-history/src/`.

| Model boundary | Implementation |
| --- | --- |
| Fixed `CompiledSchema` | `history.rs::HistoryStore::open` installs `mash.writer_schema` through `after_connect`, using the build's embedded `schema_version()`. Existing old connections retain their previous or absent setting. |
| `Begin` | `HistoryStore::write` begins a PostgreSQL transaction. The current store becomes available after its startup migration succeeds. |
| `AcquireTable` | `SELECT ... FROM mash.machines ... FOR NO KEY UPDATE` (`history.rs::MACHINE_LOCK`) acquires the machine-table lock before machine-row admission. |
| `Admit` | The same query obtains the machine row lock. Its transaction retains the table and row locks. |
| `Stage` | Earlier writes within a canonical mutation remain transaction-local. A memory or receipt operation can touch other relations before its final guarded machine update. |
| `GuardedStatement` | `mash.require_current_writer` compares the session marker with the installed build's literal schema. Migration 18 installed `18`, and migrations 19 to 22 replaced it with their own versions. The current build's schema 23 (`23_history.sql`) creates the function with the literal `23` and its `current_writer` statement triggers. Its statement triggers cover INSERT, UPDATE, DELETE and TRUNCATE on machines, chats and messages. A mismatch raises `MSH01`. |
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

PostgreSQL acquires ROW SHARE for every SELECT FOR row-lock mode, including
the machine lock's FOR NO KEY UPDATE, and ROW EXCLUSIVE for
ordinary writes. Both conflict with the migration's EXCLUSIVE mode. A
transaction waiting for a machine row can already hold ROW SHARE, so the
migration also waits for that transaction. The model retains the table lock
until commit or rollback and separates it from the row lock. [PostgreSQL
locking](https://www.postgresql.org/docs/19/explicit-locking.html)

An old transaction that has only begun holds no conflicting machine-table
lock. Its later request can wait behind the migration. Once the migration
commits, its next guarded statement observes the installed guard and fails.
Starting another transaction on the retained old pool connection has the same
result. Statement triggers run even when the statement would affect zero
rows. [PostgreSQL statement triggers](https://www.postgresql.org/docs/19/sql-createtrigger.html)

An already admitted transaction completes or rolls back before migration
acquires EXCLUSIVE. Migration 18 therefore backfills the completed canonical
state. Migration 19 retains the matching projection committed by each admitted
schema-18 writer. Requests made behind the migration wait until its commit or
rollback. The model assumes PostgreSQL's native lock manager and transactional
DDL behavior. Analytical readers can delay view replacement through their
ordinary relation locks. The model makes no progress or starvation claim.
[PostgreSQL LOCK](https://www.postgresql.org/docs/19/sql-lock.html)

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

Current evidence covers the fencing mechanism and the one-step schema, in
`history/tests/schema.rs` and `history/earlier.rs`:

- `postgres_history_writer_guard_fences_connections_of_another_schema` opens
  the current store, commits a guarded write, then connects with marker 22,
  marker 24 and no marker. Each guarded statement on machines, chats and
  messages fails with `MSH01`; work staged in a transaction before a refused
  statement rolls back with it; reads are not fenced.
- `postgres_history_empty_database_opens_to_one_ledger_row_and_reopening_changes_nothing`
  and `postgres_history_failed_first_migration_leaves_no_schema_and_can_be_repeated`
  check `CommitMigration` and `RollbackMigration` for the only migration there
  is: the schema and its ledger row appear together or not at all.
- `postgres_history_earlier_database_is_refused_and_left_unchanged` and
  `postgres_history_opens_with_no_ledger_an_empty_one_or_only_this_schema`
  check that a database of an earlier schema is never migrated.

Draining an admitted writer during an upgrade (`RequestMigration`,
`AcquireMigration`, `MigrationWaitsForWriters`,
`AdmittedOldFinishesBeforeMigration`) is currently untested against
PostgreSQL, because the build has no upgrade step to run under a live writer.
It must be tested again with the first migration after schema 23.

The transitions the model was written for were exercised by regressions in
releases through 0.4.2, removed with their migrations. For schema 17 to 18,
a helper waited for an ungranted ExclusiveLock in `pg_locks`, let the old
admitted writer change metadata and commit, and checked that the backfill
included those changes; a transaction begun before migration staged a payload
update afterward and failed its guarded chat deletion, its rollback restoring
the payload; a retained unmarked pool failed a later machine update; and
migration rollback and exact projection backfill were checked. For schema 18
to 19, the regression started with stored projection data, rolled back a
failed migration, compared the previous view, guard, ledger and projection,
waited for the migration's pending EXCLUSIVE lock, committed an admitted
marker-18 correction and checked canonical and projection parity after the
upgrade; a retained marker-18 connection failed with `MSH01`, and a
transaction begun before migration that hit the new guard rolled back and
preserved the admitted correction. Both model configurations and their
expected counterexamples pass TLC. SQL authorization and planner behavior are
covered by the backend regressions for
[analytics authorization](analytics-authorization.md).

The model abstracts each successful canonical mutation into one immutable
batch identifier and receipt. Projection backfill is a set copy in the
schema-17 configuration. The schema-18 configuration preserves the existing
projection without a backfill action. Payload parsing, schema column values,
the projection's physical storage, foreign keys, authentication, machine deletion and search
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

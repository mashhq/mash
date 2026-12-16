# Analytical authorization

`AnalyticsAuthorization.tla` models the database authorization used by direct
analytical SQL and bounded analytical datasets. PostgreSQL applies the group
and machine scope through security-barrier views. Queries use the separate
`mash_analytics_reader` login. Its database privileges prevent access to the
canonical schema, context table and owner role.

The model covers two backend PIDs, two connection lifetimes per PID, two
transactions per lifetime and two admitted requests in total. Three scopes
exercise both group and machine differences. A scope represents one permitted
group-machine pair. Time advances through three abstract instants. Cleanup can
be delayed indefinitely, and process interruption can omit it entirely.

## Source mapping

The implementation lives in
`crates/mash-history/src/history/analytics/security.rs`. The protected context and
scoped views are installed by schema 23
(`crates/mash-history/migrations/23_history.sql`, the build's only migration):
the table `mash.analytics_context`, the function
`mash_analytics_v1.authorized_scope()` and the `mash_analytics_v1` views. The
authorization function is `STABLE`, so it is evaluated once within each SQL
statement, and it compares the deadline with that statement's start time
(`statement_timestamp()`). Prepared statements recheck it on every execution.
This lets PostgreSQL prune unused text columns and inline the read-only
analytical CTEs.

The message metadata projection's views, `mash.authorized_message_analytics`
and `mash_analytics_v1.message_analytics`, use the same authorization
function, group and machine filters, and tombstone exclusion. They participate
in the reader's existing repeatable-read transaction. The projection table
`mash.message_analytics` is one ordinary PostgreSQL table on which the reader
holds no privilege; it reads only through the outer view. Releases through
0.4.2 kept the projection in a TimescaleDB hypertable and also verified that
the reader could execute no extension routine; with no extension in use that
check and the reader's extension-specific planner setting are gone. The
modeled `Read` and privilege boundaries are unchanged, and the model requires
no action or assumption about the physical storage.

| Model action | Application or PostgreSQL boundary |
| --- | --- |
| `Begin` | `analytics_session` acquires a restricted reader connection, reads its PID before the transaction and issues `BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY`. |
| `Install` | The owner connection commits `analytics_context` using the reader's PID, `backend_start`, `xact_start`, authenticated scope, request nonce and deadline. This is a separate transaction. |
| `Prepare` | The first reader query captures the repeatable-read snapshot after the context commit. The implementation sets transaction-local execution settings at this point. |
| `Read` | At SQL statement admission, `authorized_scope()` matches the current backend and transaction identities and checks the statement start against the deadline. The security-barrier views expose only rows in the resulting scope. |
| `RawTransaction` | A hypothetical SQL-guard bypass begins another transaction on the same connection. It receives no authorization for that transaction. |
| `Rollback` | `AnalyticsSession::finish` awaits the reader's rollback. |
| `Finish` | The owner deletes the exact request nonce before the connection returns to the reader pool. |
| `Cancel` | Dropping an active guard marks its reader connection for closure and schedules bounded owner cleanup. The process-crash variant schedules no cleanup. |
| `Reconnect` | A new connection reuses a PID with a different backend start identity. A transaction-start identity may repeat across these connection lifetimes. |
| `Cleanup` | A delayed cancellation task deletes only its exact request nonce. |
| `Tick` | Wall-clock time advances toward or beyond an authorization deadline. |
| `Expire` | A later owner operation deletes expired context rows. |

Snapshots retain the context row visible when the reader first queries the
database. Later owner deletion can therefore coexist with an already-admitted
reader. The deadline and transaction checks apply to that snapshot's row.
Closing a cancelled connection means its results cannot be returned through the
cancelled future or reassigned through the pool. Physical socket closure and
server query termination can complete asynchronously. A statement admitted
before expiry may finish after expiry. PostgreSQL's statement timeout bounds
that execution, and the application's request timeout bounds the complete
multi-statement operation. A later statement receives an empty authorized
scope after expiry. Deleting the owner context does not revoke a context
already visible in the reader's repeatable-read snapshot.

Structured builder requests compile in
`crates/mash-history/src/history/analytics/builder_execution.rs` before entering
the same analytical executor. Their outer request deadline includes compilation
admission. Expiry after a reader session begins uses the existing `Cancel`
action. Expiry during compilation creates no reader authorization context. The
model's actions and assumptions also cover this entry point.

## Checked properties

- `NoScopeLeak` requires every returned scope to match the admitted request,
  backend lifetime and transaction, within its deadline. Unregistered reader
  transactions have no authorized scope.
- `ReadyCanRead` checks that an admitted reader can find its context before its
  deadline. Taking the first snapshot too early violates this property.
- `InstalledContextPresent` requires an installed, unexpired context to survive
  until the reader can capture it. A delayed cleanup for an older request must
  preserve the replacement context.
- `TypeOK` bounds phases, counters, scopes, cleanup identities and time.

The five deliberate mutations remove the backend check, transaction check,
deadline check, exact cleanup nonce or snapshot ordering. The first three must
violate `NoScopeLeak`. Broad cleanup must violate `InstalledContextPresent`.
An early snapshot must violate `ReadyCanRead`. The checker requires the named
invariant violation for each case.

## Assumptions and limits

The model assumes PostgreSQL provides transaction atomicity, repeatable-read
snapshots, security-barrier view semantics and truthful backend activity
metadata. Backend start and transaction start identities distinguish the
connection and transaction lifetimes being compared. The owner can inspect
reader session statistics through inherited membership in the reader role.
The reader has no reciprocal membership. Database administrators and the
authenticated scope supplied by the service are trusted inputs.

The model abstracts the privilege boundary as an inability to write the
context or assume the owner role. Disposable PostgreSQL tests exercise those
permissions using a non-superuser owner. SQL parsing, function allowlists,
credential masking, SQLx protocol behavior, TLS, physical database durability
and planner behavior require their own tests. Cleanup can remain pending
indefinitely. Availability checks end at the request deadline. Larger machine
selections, pool sizes and timestamp domains require additional model bounds.
`Read` models statement admission atomically. Execution duration and timeout
cancellation are exercised by database tests rather than represented as extra
TLA+ phases. The existing model and its deliberate mutations remain unchanged.

The SQL guard remains required. A shared restricted database login can inspect
its own role's sessions through PostgreSQL system catalogs. The application
rejects catalog access and unapproved functions before executing user SQL.

## Boundary regressions

`history::analytics::security_tests` exercises database permissions independently
of the query parser, including raw-table and context denial, owner-role
escalation, ineffective scope GUC changes, machine and group isolation,
transaction replacement, deadlines, cancelled-guard cleanup and simultaneous
requests on the same reader pool. `source_tests` and `tests` exercise the
ordinary analytical entry points, masking, provenance and output limits through
the restricted login.

The focused command is

```bash
agent-test bash protocol/check.sh AnalyticsAuthorization
```

The verified positive configuration explored 2,906,109 distinct states with a
maximum depth of 26. All five deliberate mutations produced their named
counterexamples. This result applies to the bounded model and is supplemented
by the PostgreSQL regressions above.

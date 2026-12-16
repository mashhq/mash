# PostgreSQL migrations

The Mash service owns one canonical PostgreSQL schema. Embedded SQLx migrations
live in `crates/mash-history/migrations/`. `HistoryStore::open` applies them
during explicit service startup. Health checks and ordinary reads inspect
readiness without running migrations.

## Migration ledger and compatibility

SQLx records applied versions and checksums in `public._sqlx_migrations` and
serializes migration execution with its PostgreSQL lock. Writer connections
pin `search_path = public` before the migrator runs, including when the login
name is `mash`. This keeps repeat starts on the same ledger.

Keep released migrations immutable. Add a new monotonic version for each schema
change. `HistoryStore::schema_version` reports the latest embedded version,
which both binaries expose as `postgres_schema` in version information.
Migration failure prevents listener startup.

Validate existing data preservation, repeated opens, rejected incompatible
schemas and concurrent migration attempts. Use disposable PostgreSQL with
bounded resources. Tests must inspect persisted history, ownership, ancestry,
coverage, receipts and tombstones after recovery.

## Writer coordination and failure tests

Canonical writes lock the authenticated machine's PostgreSQL row. An ingestion
command's effects and receipt commit together. Separate machines can progress
concurrently, while same-machine mutations serialize.

Review transaction boundaries when adding a migration or changing durable
protocol state. SQLx migration locking and ordinary machine row locks have
different lifetimes. Long-running API processes must use compatible schemas
and settings throughout a rollout.

Failure tests should distinguish rollback before commit, process termination
after commit and recovery after reopen. A passing process-crash test establishes
that scenario's observed behavior. Keep the corresponding bounded
[protocol models](../../protocol/README.md) synchronized when ordering changes.

## Analytical reader privileges

The service uses a separate restricted login named `mash_analytics_reader`.
Its credential is supplied by `analytics_database_url_env`. Startup validates
the reader's role attributes and privileges before opening its bounded pool.

The reader has no role memberships and cannot own or mutate canonical tables.
The owner inherits the reader role with `SET FALSE` so it can inspect that
reader's transaction/session metadata for protected authorization context.
Security-barrier analytical views expose the scoped masked contract.
Compose initializes the roles before SQLx applies the schema migrations.

## Qdrant changes are independent

A PostgreSQL schema change preserves valid Qdrant search data when message
identities, prepared dialogue and retrieval semantics remain compatible.
Update payloads, filter indexes or supported settings only where needed.
Recompute vectors when their actual input or embedding recipe changes.

Canonical commit precedes search mutation and certification. A failed refresh
leaves retained history readable and views unready. Service replay rebuilds
those views from PostgreSQL. Views activation and query-policy activation have
their own revision checks.

## Deployment transition

Back up PostgreSQL and the service configuration/state before an upgrade.
Retain client ingestion identities and pending queues across client upgrades.
After starting the matching service build, verify readiness before resuming
uploads. Follow the [operator upgrade procedure](upgrades.md).

Legacy canonical SQLite files require an explicitly verified transition using
the older release and preserved backups. Current SQLx migrations operate on
PostgreSQL. Native provider SQLite databases remain read-only inputs and retain
their provider's own schemas.

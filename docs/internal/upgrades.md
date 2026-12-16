# Upgrades and backups

[Documentation](../README.md) · [Project home](../../README.md)

The [migration contract](database-migrations.md) defines PostgreSQL startup
migrations and independent Qdrant view compatibility. User-facing instructions
live in [upgrades and backups](../upgrades.md).

## Make a portable backup

```sh
mash export /absolute/path/to/new-backup
```

The service exports the authenticated machine's canonical chats, messages,
source contributions, ancestry, retained attachments, coverage, tombstones and
memory. The archive has typed bounded frames, a manifest and checksums.
Credentials, models, provider files and derived search data are excluded.

Treat the archive as sensitive canonical history. Output masking does not
remove every private field from a backup. Keep configuration and credentials
in a separate private backup.

## Restore to a new machine identity

Configure a fresh machine registration and unused client delivery state, then
run the import through that configuration.

```sh
mash --config /absolute/path/to/restored/config.toml import /absolute/path/to/new-backup
mash --config /absolute/path/to/restored/config.toml list-chats
```

The service validates archive framing, digest, ownership and domain constraints
before committing the imported history. It records an operation receipt with
the import. Repeating the same operation can recover its outcome. Reusing an
operation identity with a different digest is rejected.

Imports require an empty destination machine. Ownership is remapped to that
machine, and retained source contributions support subsequent native ingestion.
Inspect history and service readiness after import. A failed view refresh can
be repaired from PostgreSQL with service replay.

## Upgrade the service and clients

1. Stop or pause client watchers.
2. Export needed machine histories and take a PostgreSQL backup.
3. Preserve service configuration, credentials and its state volume.
4. Replace the Compose service binary with the matching release and run
   `docker compose up -d --build --wait`.
5. Check service logs and readiness, then update clients. Running MCP sessions
   switch to the updated `mash` on their next call.
6. Resume indexing and verify receipts and search freshness.

PostgreSQL major-version upgrades require PostgreSQL's own data migration or
backup/restore procedure. Replacing an image tag alone does not upgrade a data
directory. Qdrant data remains independently rebuildable from canonical history.

An old service binary may reject an upgraded schema. Restore a matching backup
with its matching configuration for rollback, or use a compatible forward
release. Avoid switching executable versions against a partially changed store.

## Legacy SQLite history

Keep old files and the executable that understands them until the transition
has been checked. The current service archive format is defined by
`shared/protocol/archive.rs` and `history/archive/format.rs`.
Older SQLite archives need a separately verified conversion.

Where provider histories still exist, a new machine registration can ingest
them directly into the service. Compare identities, counts, branches, tools,
attachments and privacy behavior before retiring the old retained history.
History absent from provider files requires explicit recovery from the preserved
canonical backup.

## Models and search views

Model installation is explicit through `mash models install`. Preserve the
selected model generation while a running process holds its lease. Match the
service embedding recipe to the client query model.

Use `--activate-views --replay-views` for an intentional build-recipe change,
`--activate-query` for persisted retrieval policy and `--activate-memory`
for Qdrant memory placement. See
[Compose semantic setup](../../deployment/compose/README.md#semantic-search)
and the [service API reference](shared-api.md#qdrant-shared-storage).

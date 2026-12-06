# Back up and restore your history

Use a portable backup to move retained history to another Mash service or
restore a separate copy. To save a conversation for reading or sharing, use
[transcript export](dashboard.md#save-a-transcript).

For a complete service backup, save its PostgreSQL database and Mash service
state together. The database uses TimescaleDB Hypercore. A database restore
requires the matching extension and its `timescaledb_pre_restore()` and
`timescaledb_post_restore()` steps around `pg_restore`. Follow the tested
[Compose backup and restore procedure](../deployment/compose/README.md#back-up-and-restore-postgresql).

## Make a portable backup

Choose a new directory in a private location. Keep quotes around paths with
spaces.

```sh
mash export "/absolute/path/to/new-backup"
```

Mash downloads the configured machine's retained history from your service.
The result reports the chat and message counts. The directory contains
`history.jsonl` and `manifest.json`. Keep both files together.

The archive includes chats, messages, branch relationships, retained
attachments, saved memories and their supporting evidence, and deletion
records. It preserves the chat, message and memory identifiers that connect
these records.

**Keep backups private.** They contain canonical chat text, including
credentials that may be masked in search results. Save service credentials,
configuration, models and the agents' original history files separately.
Repeat the export with each machine's configuration to back up its history.

## Restore without replacing your current history

Add a new machine to your Mash service and save its connection settings in a
separate configuration directory. Import before running its first index.
The service and the machine's upload queue must both be unused.

For example, with the new machine configured in
`/absolute/path/to/restored/node.toml`, run

```sh
mash --config "/absolute/path/to/restored/node.toml" import "/absolute/path/to/new-backup"
mash --config "/absolute/path/to/restored/node.toml" list-chats --limit 5
```

Mash verifies the archive, imports it in one database transaction and rebuilds
its search data. The result includes a receipt and reports whether search is
ready. If the connection drops, run the same import command again. Its
operation identifier lets the service return the original receipt.

An import requires a running Mash service. Keep older archive formats and the
Mash version that created them for recovery. Current portable archives use
format version 1 with the two files listed above.

## Make the restored chats searchable

A successful import prepares search automatically. Check it with a phrase
from a restored conversation.

```sh
mash --config "/absolute/path/to/restored/node.toml" search "a phrase you remember" --intent exact-mention
```

Keep using the restored machine's configuration when reading that copy. To
start collecting new chats there, add the histories you want it to read and
run `mash index`.

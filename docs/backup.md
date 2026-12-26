# Back up and restore your history

Use a portable backup to move retained history to another Ragabond service or
restore a separate copy. To save a conversation for reading or sharing, use
[transcript export](dashboard.md#save-a-transcript).

For a complete service backup, save its PostgreSQL database and Ragabond service
state together. The database is ordinary PostgreSQL 19, so `pg_dump` and
`pg_restore` back it up and restore it without extra steps. Restore into the
same PostgreSQL major version, and follow the
[Compose backup and restore procedure](../deployment/compose/README.md#back-up-and-restore-postgresql).
A database backup made while the service ran Mash 0.4.2 or earlier restores
only into that release's database image, and Mash 0.5 does not read the
result. To move 0.4 history into 0.5, use a portable backup:
[Upgrade from Mash 0.4](upgrades.md#upgrade-from-mash-04).

## Make a portable backup

Choose a new directory in a private location. Keep quotes around paths with
spaces.

```sh
mash export "/absolute/path/to/new-backup"
```

Ragabond downloads the configured machine's retained history from your service.
The result reports the chat and message counts. The directory contains
`history.jsonl` and `manifest.json`. Keep both files together.

The archive includes chats, messages, branch relationships, retained
attachments, saved memories with their supporting evidence and your reviews
of them, deletion records, and your projects: the names you gave them and the
addresses and this machine's folders that belong to them. It preserves the
chat, message and memory identifiers that connect these records. On restore,
a project that the service already describes keeps what it says.

**Keep backups private.** They contain canonical chat text, including
credentials that may be masked in search results. Save service credentials,
configuration, models and the agents' original history files separately.
Repeat the export with each machine's configuration to back up its history.

## Restore without replacing your current history

Add a new machine to your Ragabond service and save its connection settings in a
separate configuration directory. Import before running its first index.
The service and the machine's upload queue must both be unused.

For example, with the new machine configured in
`/absolute/path/to/restored/node.toml`, run

```sh
mash --config "/absolute/path/to/restored/node.toml" import "/absolute/path/to/new-backup"
mash --config "/absolute/path/to/restored/node.toml" list-chats --limit 5
```

Ragabond verifies the archive, imports it in one database transaction and rebuilds
its search data. The result includes a receipt and reports whether search is
ready. If the connection drops, run the same import command again. Its
operation identifier lets the service return the original receipt.

An import requires a running Ragabond service. Keep older archive formats and the
Ragabond version that created them for recovery. Current portable archives use
format version 3 when they contain agent-chat source details, and format 2
otherwise. Formats 1 and 2 still import; format 1 chats join projects by the
rules alone. An older Ragabond must be upgraded before importing a format 3 archive.

## Make the restored chats searchable

A successful import prepares search automatically. Check it with a phrase
from a restored conversation.

```sh
mash --config "/absolute/path/to/restored/node.toml" search "a phrase you remember" --intent exact-mention
```

Keep using the restored machine's configuration when reading that copy. To
start collecting new chats there, add the histories you want it to read and
run `mash index`.

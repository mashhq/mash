# Mash 0.3 index converter

`mash-legacy-convert` reads the SQLite index Mash 0.3 kept on a computer
(`~/.mash/mash.sqlite3`, schema 71) and writes a directory that `mash import`
loads into a Mash service: chats, messages, retained attachments, the chats
you asked Mash to forget, and saved memory. It opens the index read-only and
contacts nothing.

```sh
uvx --from "git+https://github.com/mashhq/mash#subdirectory=tools/legacy-index" \
  mash-legacy-convert ~/mash-0.3-history
mash import ~/mash-0.3-history
```

The user guide is [Upgrade from Mash 0.3](../../docs/upgrades.md#upgrade-from-mash-03).
The directory holds your chats in full; keep it private and delete it once
the import has finished.

Check a change with `just legacy-index-check`.

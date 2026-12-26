# Upgrade Ragabond

Upgrade the service first, then the computers that use it: a service keeps
working with computers a version behind it, so they need not all move at once.
Back up retained history and service state before changing binaries or
database versions.
[Make a portable backup](backup.md#make-a-portable-backup)

- **Coming from Mash 0.3 or earlier?** [Upgrade from Mash 0.3](#upgrade-from-mash-03).
  Ragabond now keeps history in a service, so that upgrade has its own steps.
- **Coming from Mash 0.4?** [Upgrade from Mash 0.4](#upgrade-from-mash-04).
  Mash 0.5 starts a new history database, so you index again, and saved
  memory crosses only through a backup you make before upgrading.
- **Already on 0.5?** Follow the steps below.

## Upgrade path

Mash 0.5 is a required stop. From 0.5 on, every release upgrades an
installation in place: the service migrates its history database when it
starts and keeps your history, saved memory and search data. You can skip
releases after 0.5. Earlier releases move to 0.5 or later once, their own way:

| From | Move with |
| --- | --- |
| 0.4 | [Upgrade from Mash 0.4](#upgrade-from-mash-04): a new, empty history database that you index again, with saved memory carried in a backup made with 0.4 |
| 0.3 or earlier | [Upgrade from Mash 0.3](#upgrade-from-mash-03): convert the old index and import it |

A service never changes a history database it cannot upgrade in place. It
stops at startup, leaves the database as it was, and names the versions
involved: a database from Mash 0.4 or earlier needs the move above, and one
that a newer Ragabond has already upgraded needs that release or a newer one,
because Ragabond never downgrades a database. For a service on this computer
without containers, `mash services start`, `mash status` and `mash doctor`
repeat what it said; in containers, `docker compose logs mash` shows it.

Some upgrades also change how Ragabond reads your agents' history, and the first
`mash index` afterwards reads every chat again.
[After an upgrade that rereads history](#after-an-upgrade-that-rereads-history)

## Upgrade an existing installation

After the usage outbox upgrade, Ragabond delivers diagnostics for eligible new
calls to its configured server. Existing SQLite rows stay local. Set
`[usage] upload_diagnostics = false` on a node to keep its new diagnostics local.
[What the usage log keeps](privacy.md#the-usage-log)

1. Stop client watchers and let active indexing finish. Close connected agents
   and dashboards so they restart with the updated executable.
2. Export each machine's retained history using its configuration. Keep the
   current executable or release archive until the upgrade is verified.

   ```sh
   mash --version
   mash export "/absolute/path/to/new-backup"
   ```

3. Back up PostgreSQL and the Ragabond service-state volume. Preserve the client
   configuration, credentials and pending-upload state.
4. Upgrade the service in its existing installation directory. If this upgrade
   removes the separate Insights runtime, follow the
   [report storage handoff](#move-from-the-separate-insights-runtime) before
   starting the new service. For a Compose source build, use the
   [Compose upgrade procedure](../deployment/compose/README.md#preserve-saved-reports-during-an-upgrade).

5. [Update each client](#install-the-new-version), then check the service and
   refresh native history.

   ```sh
   mash status
   mash index
   mash search 'a word you remember' --intent exact-mention
   ```

6. Reopen agents and dashboards and restart the watchers you stopped.

Service startup applies supported PostgreSQL migrations under database locking.
Readiness and diagnostic requests inspect the schema without migrating it.
Search data is reused when its recipe and canonical inputs remain compatible.

### Move from the separate Insights runtime

Insights runs in the Ragabond server after the upgrade. Upgrade a local
installation with `mash services start`. For a Compose release bundle, unpack
it in the existing bundle directory and run `./install.sh`. The upgrade stops
the old Insights writer and keeps the reports and paid results in their
existing service storage. Keep your backups until you have opened a saved
report on the upgraded service.

If you maintain your own server configuration, remove the old
`insights_url_env` and `insights_token_env` entries. Keep
`insights_reports_dir` pointing to the existing reports directory. For Compose,
follow the [saved report upgrade instructions](../deployment/compose/README.md#preserve-saved-reports-during-an-upgrade).

If you configured a separate local executable, remove `executable` from the
`[analytics]` section of your node configuration. Keep a backup of any local
reports beside that configuration. The service uses its own saved reports.
Scripts that used the Python SDK can submit SQL through [mash query](insights.md#query-from-the-command-line).

### The desktop app updates itself

When a newer version exists, the Ragabond app shows a banner across the top of
its window that names the version. Nothing is ever installed until you
choose to update; **Later** puts the banner away until the app next starts
or a newer version appears.

On macOS, and on Linux when you run the AppImage, the app downloads new
versions in the background, and the button is **Update and restart**. It
installs the update and restarts the app's Ragabond client processes.
Upgrade the Compose service separately. The menu bar
menu offers the same update as **Ragabond (version) Is Available — Update and
Restart**, which does what the banner's button does, and **Check for
Updates…** checks now and brings the banner forward when there is a newer
version. If the update cannot be installed, the banner says why and offers
**Download instead**.

Where the app does not update itself, the button is **Download update**,
which opens the downloads page; install the new version over the old one.
For the apt package the banner shows the `apt` command instead.

- **Updates** in the same menu chooses **Stable**, the published releases, or
  **Main (latest build)**, every build of the development branch. The
  choice decides only which versions you are offered.
- If you installed the `mash` command with **Install Command-Line Tool…**,
  or the Windows app installed it, it runs the app's own `mash` and updates
  with the app. A `mash` you
  installed another way (the install script, Homebrew, Scoop) updates
  separately; the app tells you when the two differ and, on a Mac, offers to
  use its own everywhere.
- If a new version cannot start, choose **Go Back to Previous Version** in
  the menu.
- The apt package `mash-desktop` is updated by `apt`, together with
  `mash-cli`. On Windows, install the new version over the old one.

### Install the new version

Choose the method you already use. For the shell or PowerShell script, rerun
the [binary-only installer command](installation.md#recommended-release-installers)
using the same install directory. If you set `MASH_VERSION`, change it to
the release you want.

| Installed with | Update command |
| --- | --- |
| Homebrew | `brew update && brew upgrade mashhq/tap/mash` |
| apt | `sudo apt update && sudo apt install --only-upgrade mash-cli` |
| Scoop | Run `scoop update`, then `scoop update mash`. |
| mise | `mise upgrade github:ragabondhq/ragabond` |
| cargo-binstall | Install the [full release archive](downloads.md) to get the reader packages alongside Ragabond. |
| Source | [Build the revision you want](install-methods.md#build-from-source), including the web files if you use the dashboard. |

If you installed the first release's Debian package under the name `mash`,
follow the [apt install steps](install-methods.md#apt-debian-or-ubuntu) to
switch to `mash-cli`. If you pinned an exact version in mise, change the pin
to the version you want.

If `mash --version` still shows the old version, check which executable your
shell finds with `command -v mash` on macOS or Linux, or
`(Get-Command mash).Source` in PowerShell. Use the updated executable's path
for the checks above.


<span id="if-the-index-format-changes"></span>

### If the database format changes

`mash --version-info` and `mash-server --version-info` report
`postgres_schema`. A newer service upgrades a database it supports in place
when it starts; an older service then refuses to start on it and leaves it
unchanged. Preserve the database and use the release that wrote it or a newer
one; see the [upgrade path](#upgrade-path).

Schema 24 records who wrote each message, so analytics can count prompts apart
from text your agents add on your side of a chat. The first `mash index` after
the upgrade reads every agent history once more and replaces each chat, which
takes about as long as the first index did; message identities, saved memory
and search results are kept. Until it finishes, `mash status` reports the
history as [needing a reread](#after-an-upgrade-that-rereads-history) and
Insights counts automated messages as prompts.

Schema 25 records how each chat began: opened by you in an agent's own app,
or started headless by a script or another agent (`codex exec`, a Claude Code
SDK program, a subagent). The first `mash index` after the upgrade reads every
agent history once more, as for schema 24, and keeps message identities, saved
memory and search results. Until it finishes, every chat's start reads
`unknown` and Your month treats headless chats' prompts like your own.

Schema 26 changes no stored history and needs no reindex: it adds each
message's content fingerprint to the analytical views and an index over each
period's dialogue, which let Your month tell in a fraction of a second whether
a month changed since it last read it. Building the index holds writes for a
few seconds on a large history. Until the service is upgraded, Your month
reads the whole month each time, as before.

Schema 28 changes no stored history and needs no reindex: it adds the views
`memory_records`, `memory_events` and `memory_links` for analysing saved
memory, and records when each new link between records is made. Links made
earlier have no time; a supersession's is read from when its successor was
saved.

Schema 29 gives every saved memory a search key, so memory is found by its
words and ranked. The upgrade fills the key for the memory you already have,
in the same step and without a reindex; it changes nothing else stored.

Schema 30 changes no stored history and needs no reindex: it adds the views
`memory_reads` and `memory_misses`, which count how often saved memory is read
from the usage log the service already keeps.

Schema 31 changes no stored history and needs no reindex: it adds a table for
your reviews of saved memory (keep, withdraw, this one holds), which any of
your machines can make for a memory another one saved, and the view
`memory_reviews`.

Schema 32 changes no stored history and needs no reindex: it adds a table of
projects and of what else each is known by (an earlier address of a renamed
repository, a fork, a folder), and lets a saved memory's history say where a
move took it from. When the upgraded service starts it looks through stored
chats for renamed repositories, so memory saved under an earlier address is
recalled under the new one.

Schema 33 changes no stored history and needs no reindex: a review of two
memories that may conflict can now name two machines, and `memory_reviews`
gains the column `related_machine`.

Schema 34 changes no stored history and needs no reindex: it lets a chat
record the main checkout of the folder it ran in, so a Git worktree's chats
belong to the main checkout's project. Chats indexed before it keep their own
folder until their history file changes and is indexed again; chats with a
repository address already group by that address.

Schema 35 adds resolved project keys and names to the analytical views, plus
message parent IDs. The service rebuilds the project lookup at startup from
existing history and aliases. It changes no canonical history and needs no
reindex or new embeddings. Exports omit this derived lookup; imports rebuild it.

A release can also pin a newer PostgreSQL major version, whose data
directory the earlier one cannot share:
[PostgreSQL major upgrades](#postgresql-major-upgrades).

The service needs PostgreSQL 19 and none but its contrib modules, which every
official build ships. The Compose stack pins a
tested PostgreSQL image by digest. Mash 0.4 used TimescaleDB as well, and
0.5 does not read a database that 0.4 created:
[Upgrade from Mash 0.4](#upgrade-from-mash-04). Follow the
[Compose maintenance notes](../deployment/compose/README.md#data-and-maintenance)
when changing an existing deployment.

### After an upgrade that rereads history

Some releases change how Ragabond reads your agents' history, as schemas 24 and
25 did. Most such changes concern one agent, and only that agent's chats are
read again; a few concern every agent. Until the chats read by the earlier
release are read again, search is not ready and `mash status` and `mash doctor`
say how many sources wait, for which agents, and what to run. The dashboard's overview says the same, with
the command, under its **Search** line.

```text
Warning — history needs reading again: 1120 of 1519 sources on this computer (claude-code 1120) were read by an earlier release of Ragabond, so search is not ready until they are read again. Run `mash index`; it reads the most recently changed first.
```

Plain `mash index` does the reread: it reads again every source this computer
last read with an earlier release, including those older than your indexing
range. It reads the most recently changed chats first, so the ones you are
using are right within minutes, and parses a few at once (`parallel_reads` in
[the configuration](configuration.md#how-indexing-reads)). It shows each
agent's progress as sources done of found, time elapsed and an estimate from
the rate so far; the count `mash status` shows falls as it goes. A rerun picks up where an interrupted
one stopped. While the service is busy with other machines' uploads, it
waits, for up to 30 minutes, and shows `shared-waiting`, instead of failing.

An imported history needs `mash index --all-history` once: this computer did
not read those sources itself, so a plain run reads only those within your
indexing range. `mash status` names that command when it applies. A history
indexed on another computer is read again by running `mash index` there, with
the upgraded Ragabond.

<span id="upgrade-a-shared-index"></span>

### Upgrade the Ragabond service

The same service procedure applies to one machine or several. Upgrade the
Ragabond service first, then each computer. A portable export covers
the configured machine, so export each machine separately or back up the
PostgreSQL database for a complete service backup.

For a service that `mash services start` set up, upgrade the `mash` command and run
`mash services start` again: it moves the service to that release and keeps its
credentials and history. It keeps the service's runtime too: a service in
containers stays in containers, and one without stays without. For a service
without containers, the same start downloads any newer PostgreSQL or Qdrant
build the release pins. When
the release pins a newer PostgreSQL major version, that start also
[upgrades the history database](#postgresql-major-upgrades) in place.

Preserve the Ragabond state volume, which holds enrollment and administrative
state. Restore PostgreSQL and service state consistently when recovering
the whole deployment.

#### Which computers keep working

Each release speaks a numbered protocol with the service, and most releases
keep the number of the one before. A service serves computers at its own
protocol and the one before it, so after you upgrade the service, computers
still on the previous release keep publishing and searching until you upgrade
them. A computer newer than its service is refused until the service is
upgraded, and so is one more than a protocol behind it.

`mash status` shows the service's release and protocol and whether this
computer is inside its window:

```text
Service: Mash 0.5.0, protocol 2 (serves machines at protocol 1 to 2); this machine: Mash 0.5.0, protocol 2, inside its window
```

When it is not, `mash status`, `mash doctor` and every command that reaches
the service name both releases and which one to upgrade: the service, or
Ragabond on this computer.

### PostgreSQL major upgrades

A data directory written by one PostgreSQL major version, such as 19, cannot
be opened by the next. A service without containers is upgraded in place by
the first `mash services start` of the release that pins the new version. A
service in containers moves with a database backup.

#### A service without containers

Install the new release and start the service, as for any upgrade:

```sh
mash services start
```

Step 3 of the start, `Upgraded the history database` once done, does the
following, and stops with nothing changed at the first check that fails:

1. Starts the history database with the earlier PostgreSQL, which the
   previous release downloaded and which stays in
   `~/.mash/service/native/programs` until the upgrade succeeds, and counts
   its chats, messages and saved memories.
2. Checks free space on the disk that holds `~/.mash/service/native`: room
   for a backup as large as the database (the backup is usually smaller),
   plus about 540 MB for the upgraded database's own files. If there is too
   little, it says how much it needs and how much is free.
3. Backs up the whole history database with `pg_dump` to
   `~/.mash/service/native/upgrades/TIME/history.dump` and checks that the
   new PostgreSQL can read it.
4. Runs `pg_upgrade --link` with both versions. Links let the upgraded
   database share the earlier one's data files instead of copying them, so
   this takes seconds and little space.
5. Moves the upgraded database into place and the earlier one aside, to
   `~/.mash/service/native/data/postgres.old-MAJOR-TIME`; starts the upgraded
   one and checks that it holds the same chats, messages, saved memories and
   schema; then starts the service.
6. Writes `receipt.json` beside the backup and prints where both are.

The earlier directory shares its data files with the upgraded database, so
it must never be started again. Ragabond refuses to start it, even when it is
moved back into place, and `pg_upgrade` has renamed its control file so that
PostgreSQL alone does not start it either. Removing it frees little space.
Once searches and `mash status` look right, remove it with the command the
start printed, for example:

```sh
rm -rf ~/.mash/service/native/data/postgres.old-19-20271210T090000Z
```

Keep the backup until you are satisfied, then remove its directory under
`~/.mash/service/native/upgrades`.

If the start is interrupted, run `mash services start` again; it reads its
progress from `~/.mash/service/native/upgrade.json`. Until the upgraded
database has been moved into place, the earlier one is left as it was and
the upgrade starts again, reusing a backup that still matches. Once the move
has begun, the upgraded database may already have run, which changes files
the earlier one shares, so the start only goes forward: it completes the
move and the checks.

The upgrade needs the earlier PostgreSQL programs. If they are gone, for
example after `mash uninstall`, the start changes nothing and says to move
history with a [portable backup](backup.md#make-a-portable-backup) instead:
export with the release that created the database, move
`~/.mash/service/native/data/postgres` aside, start the service with the new
release and import.

#### Restore the upgrade's backup

The backup is an ordinary `pg_dump` archive of the whole history database,
which the new release's PostgreSQL restores. Use it when the upgrade's checks
fail, or to return to the history as it was before the upgrade. This replaces
the history database's contents; keep the moved directories until the
restored service works.

1. Stop the service and move the current database aside. Never start the
   `postgres.old-*` directory.

   ```sh
   mash services stop
   mv ~/.mash/service/native/data/postgres ~/.mash/service/native/data/postgres.replaced
   ```

2. Start the service, which creates a new, empty history database.

   ```sh
   mash services start
   ```

3. Restore the backup into it with the release's own `pg_restore`, using the
   port and password in `~/.mash/service/.env`. Replace the backup's path and
   the PostgreSQL directory with yours.

   ```sh
   env PGPASSWORD="$(sed -n 's/^MASH_POSTGRES_PASSWORD=//p' ~/.mash/service/.env)" \
     ~/.mash/service/native/programs/postgresql-19.0.0/bin/pg_restore \
     --host=127.0.0.1 \
     --port="$(sed -n 's/^MASH_POSTGRES_PORT=//p' ~/.mash/service/.env)" \
     --username=mash --dbname=mash --clean --if-exists --single-transaction \
     --exit-on-error ~/.mash/service/native/upgrades/TIME/history.dump
   ```

4. Restart the service and check.

   ```sh
   mash services stop
   mash services start
   mash status
   mash list-chats --limit 5
   ```

#### A service in containers

Ragabond does not upgrade a container service's database across major versions.
The PostgreSQL image keeps each major version's data in its own directory of
the history volume, so a stack that pins a newer major starts a new, empty
database beside the earlier one and leaves the earlier one untouched. Move
history across with a database backup:

1. Before installing the release, with the current stack running, make a
   database backup by the
   [Compose backup procedure](../deployment/compose/README.md#back-up-and-restore-postgresql)
   and keep the dump outside the stack's directory.
2. Install the release and start the stack. It starts with an empty history
   database.
3. Stop the `mash` service, restore the dump into the `mash` database with
   `pg_restore --clean --if-exists --single-transaction --exit-on-error`
   through `docker compose exec -T postgres`, and start `mash` again.

A [portable backup](backup.md#make-a-portable-backup) of each machine works
too, imported into the new service before its first index. Ragabond has no
two-image `pg_upgrade` for containers: it would need a container with both
PostgreSQL versions, which the official images do not provide, and the
backup is needed either way.

## Make a portable backup

[Export retained history to a private directory](backup.md#make-a-portable-backup).

## Restore without replacing your current history

[Import into an unused service machine identity](backup.md#restore-without-replacing-your-current-history).

## Upgrade from Mash 0.4

Mash 0.5 keeps history in a new PostgreSQL database and does not read the one
Mash 0.4 used, which was PostgreSQL with the TimescaleDB extension. After
upgrading, the service starts with an empty history, and you index your
agents' histories again:

```sh
mash services start
mash index
```

No flag is needed. Each computer keeps a record of what it has uploaded, and
0.5 discards the record it kept for the 0.4 service the first time it indexes,
so every history is read and uploaded again.

What you keep and what you do not:

- **Kept as they are:** the service's credentials, its port and address, this
  computer's token, your Ragabond configuration, and your agents' own history
  files, which Ragabond only ever reads.
- **Rebuilt by `mash index`:** every chat Ragabond can still read from those
  files, and the search data for them.
- **Not rebuilt by indexing:** saved memory, your decisions to forget chats,
  and chats whose files the agent has since deleted. To keep these,
  [carry them across with a portable backup](#carry-saved-memory-and-forgotten-chats-across).
- **Left untouched:** the 0.4 history itself. It stays in its own Docker or
  Podman volumes, which 0.5 neither reads nor deletes, until you
  [remove it](#remove-the-04-history).

Upgrade the service and every computer that uses it to 0.5 together: 0.4 and
0.5 do not work with each other. From 0.5 on, the service upgrades first and
computers may follow; see
[which computers keep working](#which-computers-keep-working).

Mash 0.5 is also the first release whose service can run
[without containers](local-search.md#without-containers), and what you get
depends on where you start:

- **An upgraded 0.4 installation stays in containers.** Its settings in
  `~/.mash/service` are a container service's, so `mash services start`
  keeps using Docker or Podman, which you still need. Nothing about the steps
  below changes.
- **A new installation** on Linux or Apple-silicon macOS runs the service
  without containers and needs no Docker or Podman. On Windows it runs in
  containers as before.

To leave containers behind after upgrading,
[move the service to the native runtime](#move-a-container-service-to-the-native-runtime).

### Upgrade and index again

1. If you want saved memory, forgotten chats or chats whose files are gone,
   export each machine with 0.4 before going further:
   [carry them across](#carry-saved-memory-and-forgotten-chats-across).
2. [Install the new version](#install-the-new-version) of `mash`, then start
   the service. `mash init` does the same when it starts the service.

   ```sh
   mash services start
   ```

   The first start on 0.5 downloads the PostgreSQL image (about 120 MB) and
   says, once, that this release keeps history in a new PostgreSQL database
   which starts empty, and that the earlier history is untouched in its own
   volumes.

3. Index, then search for something you remember. The first index reads all
   the history in your configured range again, so allow as long as your first
   index with 0.4 took.

   ```sh
   mash index
   mash status
   mash search 'a word you remember' --intent exact-mention
   ```

When several computers share one service, upgrade the service, then upgrade
`mash` and run `mash index` on every computer: each one uploads its own
histories again.

### Carry saved memory and forgotten chats across

A portable backup holds everything a machine's history has, including saved
memory, forgotten chats and chats whose agent files are gone. Make it with
0.4, while the service still runs 0.4, once on each machine:

```sh
mash --version
mash export "/absolute/path/to/mash-0.4-history"
```

Then upgrade and start the service as above, and import **before the first
`mash index`**: an import needs a machine with no history yet.

```sh
mash services start
mash import "/absolute/path/to/mash-0.4-history"
mash index
```

`mash index` afterwards checks the imported history against your agents'
files and adds anything newer. Keep the backup private, and delete it when
you are satisfied: it contains your chats in full.
[Back up and restore your history](backup.md)

If you have already upgraded, the 0.4 history is still there. Stop the
service, install Mash 0.4.2 again, and run its `mash services start`, which
starts the service on the earlier volumes; export, then upgrade again and
import as above. If the 0.5 service has been indexed in the meantime, import
into [a new machine identity](backup.md#restore-without-replacing-your-current-history)
instead.

### Remove the 0.4 history

The earlier release's history is in two volumes named `postgres` and `qdrant`
in the service's Compose project, which Docker and Podman list as
`mash_postgres` and `mash_qdrant`, and its database image is
`mash-postgres`. Nothing uses them after the upgrade. Removing them **deletes
the 0.4 history for good**, including any saved memory and forgotten-chat
decisions you did not export, so do it only when 0.5 has what you need.

```sh
docker volume ls --filter name=mash_
docker volume rm mash_postgres mash_qdrant
docker image ls | grep mash-postgres
docker image rm ghcr.io/mashhq/mash-postgres:0.4.2
```

With Podman, use `podman volume rm` and `podman image rm`. Do not remove
`mash_history`, `mash_search`, `mash_mash` or `mash_insights`: those are the
0.5 service's history, search data, service state and saved Insights reports.

### Move a container service to the native runtime

This is optional, and for Linux and Apple-silicon macOS only. A service keeps
the runtime it was set up with: `mash services start --runtime native` is
refused for a service that runs in containers, and Ragabond has no command that
converts one. The history of a container service is in Docker or Podman
volumes and that of a service without containers is in
`~/.mash/service/native/data`; it crosses only as a
[portable backup](backup.md#make-a-portable-backup). So you set up a new
service and index or import into it.

The upgrade from 0.4 is the moment to do it, because 0.5 starts with an empty
history either way and reads every history again. Do these steps in place of
[Upgrade and index again](#upgrade-and-index-again), before Mash 0.5 has
started the service or indexed on this computer:

1. With 0.4 still installed, export if you want saved memory, forgotten
   chats or chats whose files are gone, then stop the service.

   ```sh
   mash export "/absolute/path/to/mash-0.4-history"
   mash services stop
   ```

2. [Install the new version](#install-the-new-version) of `mash`.
3. Move the container service's settings aside. Keep them: they hold the
   credentials its volumes were created with, which starting it again needs.

   ```sh
   mv ~/.mash/service ~/.mash/service-containers
   ```

4. Start a service. With no settings in `~/.mash/service` this is a new one,
   and on Linux and Apple-silicon macOS a new one runs without containers. It
   generates new credentials and saves this computer's new token.

   ```sh
   mash services start
   ```

   If it prints an address other than the one the 0.4 service had, rerun
   `mash init` and review the service connection.

5. Import the backup, if you made one, **before the first `mash index`**.
   Then index and check.

   ```sh
   mash import "/absolute/path/to/mash-0.4-history"
   mash index
   mash status
   mash search 'a word you remember' --intent exact-mention
   ```

The 0.4 containers and volumes are untouched. To go back, stop the new
service, move its directory aside and the old one back, and run
`mash services start`. When you no longer want them, remove the containers by
running Compose in the directory you moved, then
[remove the 0.4 history](#remove-the-04-history).

```sh
cd ~/.mash/service-containers
docker compose down
```

Once Mash 0.5 has indexed into a container service, this computer's record of
what it uploaded refers to that service, and `mash import` into a new service
is refused, because an import needs a machine that has not uploaded yet.
Moving at that point is not supported yet; stay on containers, which keep
working.

A service used by several computers should stay on the
[Compose setup](../deployment/compose/README.md): running without containers
is for the service on the computer you work at.

### A server you installed with `install.sh`

Unpack the 0.5 bundle over the same directory and run `./install.sh`, as for
any [bundle upgrade](../deployment/compose/README.md#install-from-a-release).
It keeps `.env`, starts the service on a new, empty database, and says so.
Then every computer runs `mash index` again, or imports its backup first. The
earlier volumes carry the Compose project's name as their prefix, `mash`
unless you changed it; `docker volume ls` shows them.
[Compose notes for this upgrade](../deployment/compose/README.md#upgrade-from-04)

### A PostgreSQL that Ragabond's Compose files do not manage

The 0.5 server refuses a database that 0.4 created and leaves it unchanged:
it stops at startup saying the history database was created by Mash 0.4 or
earlier, and that it upgrades databases in place only from Mash 0.5 on. Create a new, empty database on
PostgreSQL 19 and point the server at it. It needs no extension, only the
[analytics reader login](../deployment/compose/README.md#build-from-source)
that the stack's `postgres-init.sh` creates. Start it with
`shared_preload_libraries=pg_stat_statements,pg_prewarm`, as the stack does,
to keep [statement statistics](troubleshooting.md#the-service-is-slow) and
restore its buffers after a start; without them it works the same. Then index again, or import a
backup first, as above. Drop the old database when you no longer need it.

<span id="replace-an-index-that-cannot-be-upgraded"></span>

## Upgrade from Mash 0.3

Mash 0.3 and earlier kept your history in a file on each computer,
`~/.mash/mash.sqlite3`, and ran its own search service. Mash 0.4 and later
keep history in the [Ragabond service](local-search.md) and do not read that
file. The service runs in Docker or Podman containers in 0.4, and from 0.5
without containers on Linux and Apple-silicon macOS. Move each computer over once.
These steps install the current release directly; the service they start is
new, so the [upgrade from 0.4](#upgrade-from-mash-04) does not apply.

1. With the old version still installed, remove its search service. Add
   `--delete-storage` to delete its search data as well.

   ```sh
   mash qdrant uninstall
   ```

2. [Install the new version](#install-the-new-version), then start the service
   and connect this computer to it without indexing yet. Your existing
   configuration keeps its history locations and settings and gains the
   service connection. The previous file is kept as `config.toml.previous`.

   ```sh
   mash services start
   mash init --no-index
   ```

   If `mash init` says the configuration has a setting it does not know, the
   file used sharing settings that are gone. Run `mash init --no-index --force`
   to write a new configuration from the histories on this computer; the old
   file is kept as `config.toml.previous`.
   [Settings that are no longer accepted](#settings-that-are-no-longer-accepted)

3. Convert the old index and import it. The converter needs
   [uv](https://docs.astral.sh/uv/getting-started/installation/). It reads the
   index without changing it and writes your chats in full to a new private
   directory, including chats whose agent files are gone, the chats you
   forgot, and saved memory.

   ```sh
   uvx --from "git+https://github.com/ragabondhq/ragabond#subdirectory=tools/legacy-index" \
     mash-legacy-convert ~/mash-0.3-history
   mash import ~/mash-0.3-history
   ```

   Import before the first `mash index`: it needs a machine with no history
   yet.

4. Index all of your history once, so Ragabond checks the imported history
   against your agents' files and adds anything newer, then search for
   something you remember. `--all-history` matters this first time: it also
   reads the files older than your indexing range, which 0.3 read in a way
   this release does not accept as current, and search stays marked as not
   ready until they are read again. Later runs of `mash index` need no flag.

   ```sh
   mash index --all-history
   mash search 'a word you remember' --intent exact-mention
   ```

5. Delete `~/mash-0.3-history`. Keep `~/.mash/mash.sqlite3` until you are
   satisfied, then delete it too; `mash doctor` reminds you while it is there.

To start fresh instead, skip step 3. `mash index` rebuilds history from the
files your agents still keep. Saved memory, forgotten chats and chats whose
files are gone are then left behind in the old index.

The converter reads the index 0.3.0 through 0.3.3 wrote (schema 71). For an
older release, upgrade to 0.3.3 and run `mash index` once first.

## Other changes you may meet

### Qdrant upgrades

The Compose stack pins Qdrant 1.20. Upgrade its image on the existing persistent
volume only through a supported Qdrant upgrade path. Back up before changing
versions. A Ragabond restart applies supported collection settings and checks
compatibility before reporting readiness.

### The search service from 0.3 and earlier

Releases up to 0.3.3 ran their own Qdrant as a user service, set up by
`mash qdrant install`. Later releases run Qdrant inside the Ragabond service and
no longer have that command. Before upgrading from one of those releases, run
`mash qdrant uninstall` with the old version to stop and unregister that
service. Add `--delete-storage` to remove its search data as well.

### Settings that are no longer accepted

Client connections use `[server]` with the service URL, group, machine and
token environment variable. Remove legacy `[shared]`, `index.destination`,
per-provider `unshared` exclusions and client Qdrant storage settings.
Choose uploaded histories through provider roots and the indexing range.

Search construction and indexing inference belong to the service configuration.
Client configuration retains query defaults, query embeddings, reranking,
assistant settings and provider selections.
[Current configuration](configuration.md)

### Changing the embedding model

Install the required assets explicitly with `mash models install` on the
service host and searching clients. Activate the changed service recipe and
replay retained PostgreSQL history to prepare its search data. Expect search
to be unavailable until certification completes.
[Compose semantic search](../deployment/compose/README.md#semantic-search)

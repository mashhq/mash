# Upgrade Mash

Upgrade the service and its clients together. Back up retained history and
service state before changing binaries or database versions.
[Make a portable backup](backup.md#make-a-portable-backup)

- **Coming from Mash 0.3 or earlier?** [Upgrade from Mash 0.3](#upgrade-from-mash-03).
  Mash now keeps history in a service, so that upgrade has its own steps.
- **Already on 0.4?** Follow the steps below.

## Upgrade an existing installation

1. Stop client watchers and let active indexing finish. Close connected agents
   and dashboards so they restart with the updated executable.
2. Export each machine's retained history using its configuration. Keep the
   current executable or release archive until the upgrade is verified.

   ```sh
   mash --version
   mash export "/absolute/path/to/new-backup"
   ```

3. Back up PostgreSQL and the Mash service-state volume. Preserve the client
   configuration, credentials and pending-upload state.
4. Replace the Compose server binary and start the updated stack. Run these
   commands from `deployment/compose` after copying the intended Linux binary
   into `bin/mash-server`.

   ```sh
   docker compose up --build --wait
   docker compose ps
   ```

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

### The desktop app updates itself

When a newer version exists, the Mash app shows a banner across the top of
its window that names the version. Nothing is ever installed until you
choose to update; **Later** puts the banner away until the app next starts
or a newer version appears.

On macOS, and on Linux when you run the AppImage, the app downloads new
versions in the background, and the button is **Update and restart**. It
installs the update and restarts the app's Mash client processes.
Upgrade the Compose service separately. The menu bar
menu offers the same update as **Mash (version) Is Available — Update and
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
| mise | `mise upgrade github:mashhq/mash` |
| cargo-binstall | Rerun the [prebuilt install](install-methods.md#cargo-binstall). |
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
`postgres_schema`. An unsupported newer schema requires a compatible service
binary. Preserve the database and use the version that wrote it or the
documented upgrade path for that release.

Keep PostgreSQL major-version upgrades separate from a Mash binary update.
Back up its persistent volume and follow PostgreSQL's supported migration
procedure for the chosen versions.

The service also requires TimescaleDB 2.32.2 or newer. The Compose stack pins
a tested extension image. Database administrators install or upgrade the
extension before starting Mash, then reapply its restricted-reader permissions.
Mash startup checks this dependency before applying its schema migrations.
Follow the [Compose database upgrade procedure](../deployment/compose/README.md#data-and-maintenance)
when changing an existing deployment.

<span id="upgrade-a-shared-index"></span>

### Upgrade the Mash service

The same service procedure applies to one machine or several. Upgrade the
Mash service and every client to compatible releases. A portable export covers
the configured machine, so export each machine separately or back up the
PostgreSQL database for a complete service backup.

For a service that `mash services start` set up, upgrade the `mash` command and run
`mash services start` again: it moves the service to that release and keeps its
credentials and history.

Preserve the Mash state volume, which holds enrollment and administrative
state. Restore PostgreSQL and service state consistently when recovering
the whole deployment.

## Make a portable backup

[Export retained history to a private directory](backup.md#make-a-portable-backup).

## Restore without replacing your current history

[Import into an unused service machine identity](backup.md#restore-without-replacing-your-current-history).

<span id="replace-an-index-that-cannot-be-upgraded"></span>

## Upgrade from Mash 0.3

Mash 0.3 and earlier kept your history in a file on each computer,
`~/.mash/mash.sqlite3`, and ran its own search service. Mash 0.4 keeps
history in the [Mash service](local-search.md), which runs in Docker or
Podman containers, and does not read that file. Move each computer over once.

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
   uvx --from "git+https://github.com/mashhq/mash#subdirectory=tools/legacy-index" \
     mash-legacy-convert ~/mash-0.3-history
   mash import ~/mash-0.3-history
   ```

   Import before the first `mash index`: it needs a machine with no history
   yet.

4. Index, so Mash checks the imported history against your agents' files and
   adds anything newer, then search for something you remember.

   ```sh
   mash index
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

### Upgrade the Insights runtime

If you installed the optional Python runtime under its earlier `mashlytics`
name, install its replacement from your updated Mash source checkout.

```sh
just analytics-install
uv tool uninstall mashlytics
```

Mash now uses the Insights runtime in the service's Compose stack unless your
node configuration names a local one. Reports you saved with a local runtime
stay in files beside your configuration; keep `[analytics].executable` set to
go on using them, since the service keeps its own reports.

If your node configuration sets `[analytics].executable`, update it to the
`mash-insights` executable shown by `uv tool dir --bin`. Restart the dashboard
and connected agents to use the new runtime. Your saved report definitions
remain in the same location.

For Python projects, replace the dependency and import.

```sh
uv remove mashlytics
uv add /path/to/mash/insights
```

Use `from mash import insights` and `insights.connect()` in your scripts.
See the [Insights guide](insights.md#use-python) for a complete example.


### Qdrant upgrades

The Compose stack pins Qdrant 1.20. Upgrade its image on the existing persistent
volume only through a supported Qdrant upgrade path. Back up before changing
versions. A Mash restart applies supported collection settings and checks
compatibility before reporting readiness.

### The search service from 0.3 and earlier

Releases up to 0.3.3 ran their own Qdrant as a user service, set up by
`mash qdrant install`. Later releases run Qdrant inside the Mash service and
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

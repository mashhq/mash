# Run the Ragabond service

The Ragabond service is the Ragabond server, PostgreSQL for your history and Qdrant
for search, and, once you install it, the
[Insights analysis](insights.md#where-insights-runs) for themes and charts.
On a new computer [`mash init`](installation.md#start-the-ragabond-service)
starts it as part of setup. To start it by itself, or to start a stopped service or upgrade it:

```sh
mash services start
```

How the service runs depends on the computer:

| Computer | A new service runs | Needs |
| --- | --- | --- |
| Linux (x86-64 or arm64), Apple-silicon macOS | [Without containers](#without-containers), as ordinary programs of your user | Nothing installed beforehand |
| Windows | [In containers](#in-containers) by default, or in [WSL 2 without containers](#windows-with-wsl-2) | WSL 2, plus Docker or Podman with Compose for the default |

Ragabond releases through 0.4 ran the service in containers everywhere. A
service that one of them set up stays in containers after you upgrade:
[a service keeps its runtime](#a-service-keeps-its-runtime).

Either way the first run writes freshly generated credentials to
`~/.mash/service` and the service answers on this computer only, at
`http://127.0.0.1:8787`. This computer's token is saved in `~/.mash/node.env`,
so `mash init` and `mash dash` connect without asking for an address or a
token. Nothing but `mash services start` and `mash init` downloads or starts
the service: the dashboard never does.

A terminal shows the step under way on one line that updates in place, with
the time so far. Output that is not a terminal gets one line as each step
ends, on standard error, and the JSON result's `elapsed_ms` is how long the
start took and its `runtime` is `native`, `docker`, `podman`, or `wsl`.

Run `mash services start` again whenever the service is stopped, and after
upgrading Ragabond: it moves the service to the release of the `mash` you run and
keeps its credentials and history. The upgrade from Mash 0.4 is the
exception: 0.5 starts a new, empty history database and you index again.
[Upgrade from Mash 0.4](upgrades.md#upgrade-from-mash-04)
`mash services stop` stops the service and keeps everything else. Neither
command ever deletes history.

When stopping a service without containers, Ragabond lets the history database
finish writing its checkpoint, allowing up to ten minutes on a busy disk.
If the stop takes more than ten seconds, the command reports the elapsed
wait on standard error and keeps waiting; its final result stays JSON.

## Without containers

On Linux and Apple-silicon macOS a new service needs no Docker or Podman.
Ragabond downloads its own PostgreSQL and Qdrant and runs them, with the
`mash-server` installed beside `mash`, as ordinary programs of your user.

```text
Starting the Ragabond service 0.5.0 on this computer, without containers. The first start downloads PostgreSQL and Qdrant, about 140 MB on Linux and 120 MB on macOS; they take about 370 MB on Linux and 340 MB on macOS on disk.
[1/5] This computer can run the service (0:00)
[2/5] Downloaded PostgreSQL 19.0 and Qdrant 1.20.0, 139 MB (0:07)
[3/5] Created the history database (0:09)
[4/5] Started the service as the user service mash-service-1a2b3c4d.service (0:09)
[5/5] The server answers (0:12)
The Ragabond service is ready. Starting it took 12 s.
The Ragabond service 0.5.0 is running at http://127.0.0.1:8787.
This computer is personal/desktop; its token is saved for Ragabond as MASH_NODE_TOKEN.
Settings and credentials: /home/you/.mash/service
Next: mash init
```

The first start:

1. Downloads PostgreSQL 19.0 (the `theseus-rs/postgresql-binaries` build)
   and Qdrant 1.20.0 (Qdrant's own release) from GitHub: about 140 MB on
   Linux and 120 MB on macOS, which take about 370 MB on Linux and 340 MB on
   macOS on disk. The Linux x86-64 figures are measured; the others are
   computed from the published archives. Each download is a build pinned in
   your `mash`, checked against a size and SHA-256 built into it, and
   discarded when it does not match. They go to
   `~/.mash/service/native/programs`.
2. Creates the history database once, in
   `~/.mash/service/native/data`, with the generated credentials.
3. Starts PostgreSQL, Qdrant and the Ragabond server under one owner process,
   which starts a program again if it exits. PostgreSQL and Qdrant listen on
   127.0.0.1 only, on free ports chosen at the first start and saved in
   `~/.mash/service/.env`; the server listens on 127.0.0.1:8787.
4. Waits until the server answers.

On the Linux x86-64 machine it was measured on, a first start took 13
seconds with a fast connection, and a later start one second. A later start
downloads nothing, and a start while the service is running restarts nothing.

Ragabond never uses, stops or changes a PostgreSQL, Qdrant, Python or `uv` that
is already on the computer: the service runs only its own copies, on its own
ports, with its own data directory. The Linux builds carry their own C
library, so they do not depend on the distribution's version.

This runtime has been run end to end on Linux x86-64 and on an Apple-silicon
Mac. It has not yet been run on Linux arm64.

### Starting at login

Where your user has a service manager, `mash services start` registers the
service with it, so the service starts when you log in: the systemd user
manager on Linux (a unit in
`~/.config/systemd/user`) and launchd on macOS (an agent in
`~/Library/LaunchAgents`). The start says which name it registered.
`mash services stop` stops the service and removes that registration, so a
stopped service stays stopped until you run `mash services start` again.

Where there is no service manager, as in a container, a CI job or an agent's
sandbox, the service runs as a detached process instead and nothing starts
it again after a restart of the computer: run `mash services start`. To
choose this yourself, set `MASH_SERVICE_SUPERVISOR=none` when you start it.

On Linux, systemd stops a user's services when their last session ends and
starts them at their next login, not when the computer starts. To keep the
service running on a machine you are not signed in to, turn on lingering for
your user. Ragabond does not do this for you; the start and `mash doctor` say so
when it applies.

```sh
loginctl enable-linger
```

### Insights

The service runs [Insights](insights.md) when it starts.

### Logs and files

Everything a service without containers keeps is under
`~/.mash/service/native`, private to your user:

| Path | Holds |
| --- | --- |
| `programs/` | The downloaded PostgreSQL and Qdrant programs. They hold no history. |
| `data/` | Your history (`postgres`), the search data (`qdrant`), the server's state and machine enrollment (`server`) and saved Insights reports (`insights`). **Deleting it deletes the history.** |
| `logs/` | What each program said: `owner.log`, `postgres.log`, `qdrant.log` and `server.log`. |

The credentials and settings stay beside it in `~/.mash/service/.env`.

When a program keeps exiting, the owner stops starting it again after five
exits within five minutes and records why. `mash services start` then fails
with that program's name and the log to read, `mash doctor` reports the same,
and the next `mash services start` tries again.

## In containers

On Windows, and for a service that an earlier release set up,
the service runs Ragabond, PostgreSQL and Qdrant as containers, so the computer needs
[Docker](https://docs.docker.com/get-started/get-docker/) or Podman with
Compose. To run a new service in containers on Linux or Apple-silicon macOS
instead of without them, name the runtime on its first start:

```sh
mash services start --runtime docker
```

```text
Starting the Ragabond service 0.5.0 on this computer. The first start downloads its images, about 0.6 GB.
[1/4] Docker with Compose answers (0:00)
[2/4] Downloaded 4 images, 531 MB (1:32)
[3/4] Started 4 containers (1:36)
[4/4] 4 containers ready (1:52)
The Ragabond service is ready. Starting it took 1 min 52 s.
```

The first run writes the service's Compose files to `~/.mash/service`,
downloads about 0.6 GB of images and waits until every container is healthy.
The step line shows how many images are downloaded and how much has arrived,
how many containers have started and how many are healthy. If a start fails,
the error says what Docker or Podman reported, and everything Compose said is
in `~/.mash/service/start.log`. With `podman-compose`, or a Docker Compose
older than 2.21, Ragabond shows Compose's own output instead.

Without a runtime named, Ragabond prefers Docker and uses Podman when Docker is
not running. With Podman, install a Compose provider as well, such as the
`docker-compose` plugin or `podman-compose`. On Windows, both Docker Desktop
and Podman run on WSL 2:
[turn it on first](installation.md#start-the-ragabond-service).

## Windows with WSL 2

The experimental WSL 2 runtime runs Ragabond Server, PostgreSQL and Qdrant as
Linux processes. The Ragabond desktop app, CLI and agent readers still run on
Windows and connect over Windows loopback.

1. Enable WSL 2 and install a Linux distribution with a regular default
   user and a home directory on the distribution's Linux filesystem. On
   Ubuntu 24.04, install the `musl` package for the pinned PostgreSQL build.
2. In that distribution, install the Linux release of Ragabond that matches
   the Windows release. Use the Linux installer without `--setup` or
   `--dashboard`, so it only installs the binaries in `~/.local/bin`.
3. In Windows PowerShell, select the distribution by its name in
   `wsl.exe --list --verbose` and start the service.

   ```powershell
   $env:MASH_WSL_DISTRO = 'Ubuntu-24.04'
   mash services start --runtime wsl
   ```

Run `mash init` on Windows to connect. Ragabond saves your distribution and
Linux user on first start. Later, use `mash services start` or
`mash services stop` from Windows. Stop Ragabond before terminating its WSL
distribution so PostgreSQL can finish shutting down. Update the Linux
binaries to match before starting with a new Windows release.

The guest's `~/.mash/windows-service/.mash/service` holds the history and its
credentials. Stopping or uninstalling Ragabond on Windows leaves those files
and the distribution available. Back up your history before removing the
distribution. If Windows cannot connect, check WSL localhost forwarding and
port conflicts. For this runtime, change `MASH_PORT` in the guest service's
`.env` file before restarting.

## A service keeps its runtime

`--runtime` takes `auto` (the default), `native`, `docker`, `podman`, or `wsl`. It
decides only the first start. That start saves the runtime as `MASH_RUNTIME`
in `~/.mash/service/.env`, and every later start uses it: the history lives
in that runtime's storage, and Ragabond never switches or mixes runtimes by
itself.

- `auto` starts an existing service with the runtime it has. For a new one it
  chooses `native` on Linux and Apple-silicon macOS and containers on
  Windows.
- Asking for a different runtime than the service has is refused, with
  nothing changed.
- A service set up by Mash 0.4 or earlier is a container service and stays
  one.
- On Windows, use `--runtime wsl` for the experimental WSL 2 option.
- On an Intel Mac every runtime is refused: Ragabond supports
  [macOS on Apple silicon only](installation.md#start-the-ragabond-service).

History moves from one runtime to the other only through a
[portable backup](backup.md#make-a-portable-backup): `mash export` from the
service you have, then `mash import` into a new one.
[Move a container service to the native runtime](upgrades.md#move-a-container-service-to-the-native-runtime)

## Change the port

The first start uses port 8787, or the next free port after it when another
program has that one, and says which. To move the service later, set
`MASH_PORT` in `~/.mash/service/.env` and run `mash services start` again.
Then rerun `mash init` and review the service connection so this computer
uses the new address.

## Import a very large history

In a container service, PostgreSQL and the Ragabond server may each use 2 GiB of
memory. Importing a history of around a million messages needs more: set
`MASH_POSTGRES_MEMORY=6g` and `MASH_SERVER_MEMORY=4g` in
`~/.mash/service/.env`, run `mash services start`, then import. A service
without containers has no such limits, and these two settings do nothing
there. The service allows one import
30 minutes; a history of that size took 22 minutes on a fast disk.

<span id="connect-this-computer"></span>

## Use a service on another computer

The same service can accept histories from several computers on your private
network. Run it on the computer or server that stays on with the
[Compose setup](../deployment/compose/README.md), which runs in containers:
running without them is for the service on the computer you work at.

On each additional computer, open Ragabond Setup and choose **Connect to an existing
server**. Enter its address and request approval from the server's operator.
[Connect another computer](shared-index.md#join-and-review-each-computer)

For a machine that your operator already registered, you can also configure
the connection by hand. Set `MASH_NODE_TOKEN` to that machine's token in the
environment where Ragabond runs, then add its server address, group and machine
name to your configuration.

```toml
[server]
api_url = "https://mash.example.internal:8787"
group_id = "personal"
node_id = "laptop"
token_env = "MASH_NODE_TOKEN"
```

## Check or restart the service

Check the client connection with `mash status` or `mash doctor`. The latter
reports the cause and repair for a failed check. `mash services start` brings a
stopped service back and waits until it is healthy.

For a service without containers, read the programs' logs in
`~/.mash/service/native/logs`; the newest lines of `server.log`,
`postgres.log` and `qdrant.log` say why a program stopped.
[Logs and files](#logs-and-files)

For a service in containers, run Compose in `~/.mash/service`, or in the
directory you installed the Compose setup in.

```sh
cd ~/.mash/service
docker compose ps
docker compose logs mash
docker compose logs postgres
docker compose logs qdrant
```

## Where history is stored

PostgreSQL holds chats, messages, turns, tool activity and saved memories.
Qdrant holds the search data built from that history. A third store keeps
Ragabond's service state and machine enrollment.

The client retains an upload queue so interrupted ingestion can resume.
Search, reading transcripts and analysis require the configured service.
Your agents retain their original history files.

A service without containers keeps all three in
`~/.mash/service/native/data`. `mash services stop` and `mash uninstall`
leave that directory alone; deleting it deletes the stored history and
service state. Stop the service before copying the directory, or make a
[portable backup](backup.md#make-a-portable-backup) while it runs.

A service in containers keeps them in named disk volumes of Docker or Podman.
`docker compose down` stops the stack and preserves those volumes. Adding
`--volumes` deletes the stored history and service state. Follow the
[maintenance instructions](../deployment/compose/README.md#data-and-maintenance)
for backups and upgrades.

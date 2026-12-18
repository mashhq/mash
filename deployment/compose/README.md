# Run Mash with Docker Compose

This stack runs the Mash server, PostgreSQL 19, Qdrant and, when you turn it
on, the Mash Insights runtime on one computer.
Mash stores history in PostgreSQL and builds its search index in Qdrant.
PostgreSQL transactions update history and its analytical data
together.
The starter configuration enables word search. You can connect the dashboard,
CLI and agents to the same server.

On the computer you work at, `mash services start` sets the service up for
you, with generated credentials, in `~/.mash/service`: as this same stack on
Windows, and without containers on Linux and Apple-silicon macOS.
[Run the Mash service](../../docs/local-search.md) Follow this guide to run
the service on a server, to build it from source, or to operate it by hand.

PostgreSQL is the public `postgres:19.0-alpine` image and Qdrant the public
`qdrant/qdrant` image, both unmodified; `compose.yaml` pins PostgreSQL by
digest. Mash needs no PostgreSQL extension beyond two of the image's own
contrib modules, preloaded on its command line: `pg_stat_statements` for
[diagnosis](../../docs/troubleshooting.md#the-service-is-slow) and
`pg_prewarm` to restore the shared buffers after a start. The two Mash images, `mash-server`
and `mash-insights`, are published for Linux x86-64 and ARM64. To run
PostgreSQL from another registry, set `MASH_POSTGRES_IMAGE` in `.env` to an
image of the same PostgreSQL 19 release built on Alpine Linux.

Mash 0.4.2 and earlier ran PostgreSQL with the TimescaleDB extension, from a
`mash-postgres` image. Mash 0.5 does not read a database those releases
created and starts a new one: [upgrade from 0.4](#upgrade-from-04).

## Install from a release

Each release publishes a service bundle and the two Mash images it runs,
so this needs Docker with Compose and nothing else. Download the bundle,
unpack it where the service should live, and run its installer.

```bash
curl -fLO https://github.com/mashhq/mash/releases/latest/download/mash-service.tar.gz
tar -xzf mash-service.tar.gz
cd mash-service
./install.sh
```

`install.sh` checks Docker, Compose, the processor architecture, memory and
disk, then writes `.env` with four freshly generated credentials and the
release's image names. It starts the stack and waits until every service is
healthy. The first start downloads about 0.6 GB of images. It ends by printing
what `mash init` asks for. `./install.sh --check` runs only the checks and
changes nothing.

To verify the download first, compare it with the release's `SHA256SUMS`.
[Verify the checksum](../../docs/downloads.md#verify-the-checksum)

To upgrade, unpack a newer bundle over the same directory and run
`./install.sh` again. It keeps `.env` and every data volume, and moves the
service to that release's images. Upgrade the service before the `mash`
command on each computer: computers a protocol version behind the service keep
working, and one newer than the service is refused until the service catches
up. Back up first:
[back up and restore PostgreSQL](#back-up-and-restore-postgresql).
An upgrade from 0.4.2 or earlier is different: it keeps `.env` and
[starts a new, empty history database](#upgrade-from-04).

### Preserve saved reports during an upgrade

Keep the existing named `insights` volume. The server and the optional
numerical runtime both mount it, including when that runtime is off. The
server's `insights_reports_dir` names its existing
`/var/lib/mash-insights/reports` directory. Do not replace it with an empty
directory: it contains saved writeups and paid friction scores.

Earlier Insights containers used UID 10002; both report writers now use UID
10001. `install.sh` and `mash services start` stop both writers, run the
isolated `insights-ownership` maintenance job, and start the service only after
it succeeds. `mash insights install` uses that same start path. The job changes
ownership on this named volume only, keeping file contents, private directory
and file modes, and the existing shared lock files. It writes the counted
receipt `.mash-report-owner-v1.json` on that volume through a synced atomic
rename. It does not download the optional Python image.

Back up this volume before upgrading. The job requires regular files and
directories owned by UID/GID 10001 or 10002 (the initial volume root may be
root-owned); it refuses links, other filesystems, special permission bits,
unknown owners, more than 16,384 data entries (plus its two fixed receipt files)
or a depth over 64. Its retained file
descriptors prevent a changed pathname from redirecting an ownership change.
The maintenance container has no network or credentials, a read-only root
filesystem, 128 MiB of memory, one CPU, at most 32 processes and 32,768 file
descriptors. Work has a 120-second deadline and an external 130-second timeout.
The normal containers gain no privileges.

If the job refuses or is interrupted, keep both writers stopped and inspect
its output. A failed preflight changes no existing ownership. An interrupted
handoff may leave some entries owned by 10001 and others by 10002; rerunning
the same job resumes it without rewriting report data. Do not restart an old
UID-10002 runtime after a successful handoff. Custom bind mounts, runtime
images with different users and remote/custom report directories need an
explicit operator migration; this job does not change those paths.

Operators who bypass the installer, including fleet commands, must stop both
writers and run this step before their ordinary `up`:

```bash
docker compose --profile insights stop mash insights
docker compose --profile maintenance run --rm --no-deps insights-ownership
```

Use the matching new server image for the job. Inspect its successful receipt
before starting either writer. Direct `docker compose up` alone does not
perform the handoff. Source builds use the sequence below.

The rest of this guide applies to both ways of installing. In a bundle,
leave out `-f compose.build.yaml` and `--build` from its commands.

## Build from source

Install Docker with Compose. Place a Linux `mash-server` binary matching the
Docker host's architecture at `deployment/compose/bin/mash-server`.
For a source build on Linux, run these commands from the repository root.

```bash
cargo build --locked --release --bin mash-server
mkdir -p deployment/compose/bin
cp target/release/mash-server deployment/compose/bin/mash-server
cd deployment/compose
cp .env.example .env
chmod 600 .env
```

If your build uses `CARGO_TARGET_DIR`, copy the binary from that directory's
`release` folder instead. `compose.build.yaml` builds the server's image from
that binary and the Insights image from the `insights` package, under the
image names `.env` gives.
The server build also takes the numerical routines' upstream notices from
`crates/mash-server/src/insights/analysis` and includes them in the image.

Run `openssl rand -hex 32` four times and put the results in `.env`, one each
for `MASH_POSTGRES_PASSWORD`, `MASH_ANALYTICS_POSTGRES_PASSWORD`,
`MASH_QDRANT_KEY` and `MASH_NODE_TOKEN`.
Keep the PostgreSQL passwords hexadecimal so they work in the connection URLs.
The initial machine is named `desktop` in the `personal` group.

PostgreSQL creates a separate `mash_analytics_reader` login when it initializes
the history volume, through `postgres-init.sh`. Mash grants the reader access
to the authorized analytical views during its schema setup. Keep its password
distinct from the main database password. Changing either password in `.env`
for an existing volume also requires updating that PostgreSQL login's password.

Move an existing PostgreSQL installation through a logical backup and restore
into a fresh volume. This image uses Alpine Linux, and a logical restore
recreates indexes with the destination's collation libraries. The
initialization script runs only when a volume is first created.

To use a PostgreSQL 19 that you run yourself instead of the stack's, create
the database and its writer login, then create the reader as the database
administrator with the two statements in `postgres-init.sh`: a
`mash_analytics_reader` login with no administrative attributes, granted to
the writer `WITH INHERIT TRUE, SET FALSE`. Nothing else is installed there:
Mash creates its own schema when it starts, and analytical queries are
refused while the reader has more privileges than that. Point both connection URLs in the
Compose `mash` service at it.

### Start a source build

```bash
docker compose -f compose.yaml -f compose.build.yaml build mash insights-ownership
docker compose --profile insights stop mash insights
docker compose -f compose.yaml -f compose.build.yaml --profile maintenance run --rm --no-deps insights-ownership
docker compose -f compose.yaml -f compose.build.yaml up --build --wait
```

When its services are healthy, Mash is available at
`http://127.0.0.1:8787`. Subsequent starts use the same command.
With [the Insights runtime](#the-insights-runtime) turned on, the first start
builds its image, which downloads its Python libraries and takes a few minutes.
The stack uses up to 8 GiB across its four containers, with two CPU cores
available to each container. Adjust the limits in `compose.yaml` for your host.

Set `MASH_NODE_TOKEN` in the environment where you run Mash to the value you
generated in `.env`. On a new computer, run `mash init` in a terminal. Enter
the service address, group `personal`, machine ID `desktop` and token variable
`MASH_NODE_TOKEN` when prompted, then review the detected histories.

For an existing Mash configuration, choose to review its settings in
`mash init`, or add this connection while keeping its agent selections.

```toml
[server]
api_url = "http://127.0.0.1:8787"
group_id = "personal"
node_id = "desktop"
token_env = "MASH_NODE_TOKEN"
```

Setup indexes the selected histories. Run `mash index` to refresh them, then
`mash dash` to browse your history. The dashboard's
machine filter shows history from every connected machine or one selected
machine. Models are installed separately through `mash models install` when
you enable semantic search.

## Connect another computer

Set `MASH_BIND_ADDRESS` in `.env` to the host's private network address and
restart the stack. Give each machine its own node identity and bearer token
in `server.toml`, using the corresponding environment variable in the Compose
`mash` service. Keep the existing `desktop` identity for the health check, or
update its group and node headers when renaming that identity.
Point each client's `[server].api_url` at the private address.

PostgreSQL, Qdrant and, when on, the Insights runtime are attached to the internal
`storage` network. Only Mash's HTTP port is published. PostgreSQL uses `sslmode=disable` explicitly
inside that network. An external PostgreSQL connection should use
`sslmode=verify-full` with a trusted server certificate.

## The Insights runtime

The `insights` container draws charts and runs the numerical analysis behind
Insights: themes, related chats and project timelines. It listens only on the internal network. It signs nobody in. Mash signs in each machine, then passes the
machine's request to the runtime with the name of the group whose saved
reports it may read and change.
[What works without it](../../docs/insights.md#where-insights-runs)

The container is in the Compose profile `insights`, which is off unless
`.env` turns it on with these three lines:

```sh
MASH_INSIGHTS=on
COMPOSE_PROFILES=insights
MASH_INSIGHTS_URL=http://insights:8790
```

In a release bundle, set `MASH_INSIGHTS=on` in `.env` and run `./install.sh`
again; it writes the other two. `MASH_INSIGHTS=off` and `./install.sh` remove
the container again and keep its `insights` volume. A first install leaves it
off; an upgrade from a release that always ran it keeps it on. For the service
`mash services start` runs, `mash insights install` and
`mash insights uninstall` do the same.

`server.toml` names the environment variable that holds the runtime's address
with `insights_url_env`. When `MASH_INSIGHTS_URL` is empty, the server's entry
point leaves that setting out, and the server answers runtime requests by
saying it has none, as any Mash server without the setting does. Its clients
then need the runtime turned on, or [a local runtime](../../docs/insights.md#use-a-local-runtime-instead).

To run the runtime outside this stack, start
`mash-insights --serve HOST:PORT --reports-root DIRECTORY` where only the Mash
server can reach it, and set that address in the server's environment. The
runtime accepts any request that reaches it, so never publish its port.

The image has no BERTopic. Theme discovery with BERTopic needs a local runtime
installed with that extra.

## Mashy

The dashboard's assistant, [Mashy](../../docs/mashy.md), makes every model
request through the server, which adds its own key: machines hold only their
own credential. It is off until `server.toml` has an `[assistant]` table
naming the model service, its models and each group whose machines may use
it, with optional monthly limits. The container reads the key from
`MASH_ANNOTATION_KEY`, as for annotation:

```toml
[assistant]
base_url = "https://openrouter.ai/api/v1"
token_env = "MASH_ANNOTATION_KEY"
model = "provider/chat-model"
reflection_model = "provider/stronger-model"  # optional; writes Your month
reflection_max_tokens = 24000                # optional, the default
reasoning_effort = "low"                     # optional; set on every request
# max_reasoning_tokens = 2000                # optional, instead of reasoning_effort:
#                                            # OpenRouter's reasoning budget per request

[assistant.groups.personal]
monthly_token_limit = 5000000   # optional; tokens a UTC month, all machines together
monthly_cost_limit_usd = 20.00  # optional; at the service's listed prices
```

The server forwards only the requests Mash makes, with Mash's read-only
lookups, to the models named here, and refuses one that could pass a limit
before sending it. Run `./install.sh` again after changing it. For the
service `mash services start` runs, the node's `[assistant]` writes this
table for you, without limits.

## Annotation

[Annotation](../../docs/insights.md#annotate-chats) sends chats' dialogue to a
model service only when a person starts a run and confirms its estimate, or,
for a group whose table has a `background` table, by itself for chats gone
quiet, within its daily and monthly limits and only after a person approves
its estimate ([background annotation](../../docs/insights.md#background-annotation)). It is
off until `server.toml` has an `[annotation]` table naming the service, the
model and each group that may annotate. The container reads the key from
`MASH_ANNOTATION_KEY`, so name that variable and keep the key in `.env`:

```toml
[annotation]
base_url = "https://openrouter.ai/api/v1"
token_env = "MASH_ANNOTATION_KEY"
model = "provider/model-name"
reasoning_effort = "none"      # reasoning off, the default; or "low", or max_reasoning_tokens = 2000

[annotation.groups.personal]
monthly_token_limit = 5000000  # optional
estimate_margin_percent = 20   # how far past its estimate a run may go, the default

# Optional: background annotation, off without this table.
[annotation.groups.personal.background]
daily_token_limit = 200000
monthly_token_limit = 2000000
idle_minutes = 60
daily_cost_limit_usd = 0.50    # optional dollar limits
monthly_cost_limit_usd = 5.00
```

```sh
MASH_ANNOTATION_KEY=sk-...
```

Each request's reply allowance is its reply's room plus `max_reasoning_tokens`
(2,000 unless set), so a reasoning model's thinking, billed as output, cannot
run an estimate twice over; OpenRouter is also sent it as its `reasoning`
budget, other services only a `reasoning_effort`. Every request is held to
the run's limits before it is sent, the approved estimate in dollars where it
had a price ([what annotation costs](../../docs/insights.md#what-annotation-costs)).

Run `./install.sh` again after changing either: it keeps the key, and it writes
`MASH_SERVER_REVISION`, which changes with `server.toml` so Compose recreates
the server to read it. Images never hold the key. For the service
`mash services start` runs, the node's `annotate = true` (and its
`[assistant.background]`) writes both for you.

## Data and maintenance

Four named disk volumes retain PostgreSQL history (`history`), Qdrant search
data (`search`), Mash's service state (`mash`) and the reports saved in
Insights (`insights`). Docker and Podman list them with the Compose project's
name in front, as `mash_history` and so on. `docker compose down` stops and removes the containers
while preserving those volumes. `docker compose down --volumes` deletes them
and their history.

Edit `server.toml` here, then restart Mash with `docker compose restart mash`.
Startup copies that configuration into the service-state volume, beside the
enrollment and status files. Added machines and service state survive restarts.

Use `docker compose ps` for health and `docker compose logs mash` for errors.
For Mash upgrades, back up PostgreSQL and the Mash state volume, replace the
binary with the intended Linux build, then run
`docker compose -f compose.yaml -f compose.build.yaml up --build --wait`.
An installation from a release upgrades with `./install.sh` instead.
Keep database major-version upgrades as a separate, planned operation:
back up with `pg_dump` before installing a release whose image pins a newer
PostgreSQL major version, which starts an empty database beside the earlier
one, and restore into it
([PostgreSQL major upgrades](../../docs/upgrades.md#a-service-in-containers)).

The database image is pinned by digest, and a Mash release may move the pin
to a later PostgreSQL 19 minor release, which opens the same volume. Record
the PostgreSQL version with each backup.

### Upgrade from 0.4

Mash 0.5 creates its schema in one step on stock PostgreSQL and does not read
a database that 0.4.2 or an earlier release created, which used TimescaleDB.
`compose.yaml` therefore mounts new volumes: `history` for PostgreSQL and
`search` for Qdrant. The earlier release's `postgres` and `qdrant` volumes are
not mounted, read or deleted. The `mash` and `insights` volumes, `.env`, the
credentials, the port and `server.toml` are kept.

After `./install.sh` from the 0.5 bundle, or the usual `up` command from a 0.5
source checkout, the stack runs with an empty history. `install.sh` says so
once. Every computer then upgrades its `mash` command and runs `mash index`
again, which restores what its agents' files still hold. Saved memory,
forgotten chats and chats whose files are gone cross only in a portable
backup, exported with 0.4 before the upgrade and imported into 0.5 before
that computer's first index.
[Upgrade from Mash 0.4](../../docs/upgrades.md#upgrade-from-mash-04)

For a source checkout, also remove the `MASH_POSTGRES_IMAGE` line from `.env`
if it names `mash-postgres` or a TimescaleDB image, so that `compose.yaml`'s
pinned PostgreSQL is used, and delete `timescaledb-init.sql` if it is still
in the directory. `install.sh` does both.

The earlier history stays on the host until you remove it. Docker prefixes a
volume with the Compose project's name, `mash` unless you changed it.
Removing these volumes deletes the 0.4 history for good.

```bash
docker volume ls --filter name=mash_
docker volume rm mash_postgres mash_qdrant
docker image rm ghcr.io/mashhq/mash-postgres:0.4.2
```

A PostgreSQL you run yourself is not replaced for you. Pointed at a database
that 0.4 created, the 0.5 server stops at startup and leaves it unchanged.
Give it a new, empty database with the reader login described under
[Build from source](#build-from-source), then index again.

### Back up and restore PostgreSQL

Stop Mash while making a backup of the database and service-state volume.
Keep the backup files private because they contain your indexed history.

```bash
docker compose stop mash
docker compose exec -T postgres pg_dump -U mash -d mash -Fc > mash.dump
docker compose start mash
```

Restore into a fresh database using the same PostgreSQL major version as the
backup. The commands below create `mash_restore` in the
running stack. Leave Mash stopped until you have selected and verified the
restored database and restored its matching service state.

```bash
docker compose stop mash
docker compose exec -T postgres createdb -U mash mash_restore
docker compose exec -T postgres pg_restore -U mash -d mash_restore \
  --exit-on-error < mash.dump
```

Set both database connection URLs in the Compose `mash` service to use
`/mash_restore?sslmode=disable`, retaining their respective writer and reader
credentials. Start Mash with `docker compose up --wait` after restoring its
matching service state.

A dump made while the stack ran Mash 0.4.2 or earlier contains TimescaleDB's
catalogs and compressed tables. It restores only into that release's database
image, with the restore steps in that release's copy of this guide, and Mash
0.5 does not read the result: move that history with a
[portable backup](../../docs/upgrades.md#upgrade-from-mash-04). Follow Mash's backup guide for the service state and
rebuilding search from restored history.
[Mash backup guide](../../docs/backup.md) · [PostgreSQL `pg_restore`](https://www.postgresql.org/docs/19/app-pgrestore.html)

## Semantic search

Install model assets explicitly on the service host with `mash models install`.
Each client that searches by meaning also needs its own installed assets.
The server mounts the models directory read-only at `/models` and is given
it with `--models-dir`: set `MASH_MODELS_DIR` in `.env` to the installed
directory, such as `/home/mash/.mash/models` (`./models` beside
`compose.yaml` when unset, which `install.sh` creates empty). Container user
10001 must be able to read the directory and its files. The server embeds
[topic](../../docs/insights.md#topics) phrases with these models whatever
`server.toml` says about search.

In `server.toml`, set `[views.build] representations = "lexical-and-dense"`.
To activate that recipe and rebuild retained history, create
`compose.override.yaml` beside `compose.yaml` with the activation flags,
then start the stack again:

```yaml
services:
  mash:
    command: [--models-dir, /models, --activate-views, --replay-views]
``` Allow the initial replay to finish.
Check `docker compose logs mash` and `mash status` for readiness. Increase the
Mash container's memory limit if the installed model requires more than the
starter allocation.

After the replay succeeds, remove the override and run
`docker compose up --wait` again. The history remains in PostgreSQL throughout recipe changes.

## Validate this setup

```bash
uv run --no-project python deployment/compose/test_compose.py
```

Run the validation command from the repository root. It uses disposable test
credentials to check the resolved Compose model and configuration without
starting services.

For disposable startup and restart acceptance with a built server, run
`bash deployment/compose/smoke.sh /absolute/path/to/mash-server`.
It uses a unique Compose project and random credentials, checks authentication
and the analytical schema, runs an analytical query before and after restart,
then removes its containers and volumes.
Set `MASH_COMPOSE_ARTIFACTS` to choose where its logs and temporary build files
are kept. On Xenia, run this script through `agent-test`.

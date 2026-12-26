# Troubleshooting

| What you see | Where to start |
| --- | --- |
| The terminal cannot find `mash`, or PowerShell says the term is unrecognized | [Find the installed command](#ragabond-command-not-found) |
| Setup says it could not reach the search service | [Check the Ragabond service](#qdrant-connection-failed) |
| The dashboard address does not open | [Check dashboard startup](#the-dashboard-doesnt-open) |
| Ragabond found no history, or nothing is indexed yet | [Check history setup](#nothing-is-indexed-yet) |
| A chat is missing, or a search finds nothing | [Find a missing chat](find-missing-chat.md) |
| A coding agent cannot see Ragabond | [Check the agent connection](#my-agent-cannot-find-ragabond) |
| An upgrade says the index schema is incompatible | [Recover or upgrade the index](#the-index-schema-is-older-or-newer-than-ragabond) |

Still stuck or concerned about a security problem? [Get help](#get-help).

## Check what Ragabond sees

If the symptom is unclear, run the read-only diagnosis.

```sh
mash doctor
```

Look in `findings` for entries with `"state": "problem"`. The `summary` says
what is wrong, and `repair`, when present, gives a command or instruction.
The command exits 1 if it finds a problem. Entries marked `warning` point out
things worth checking. `mash doctor` leaves your setup
and history as they were.

A `copies` warning means something on this computer runs a different copy of
Ragabond from the one you ran: the `mash` your terminal finds, another `mash`
behind it on your PATH (such as the Windows app's command behind a winget
copy), a background service, or an agent's connection. Two copies at different versions is a
common reason search stops after an update. Update the other copy with the
command shown, or, in the Mac app, choose **Use the App’s Ragabond Everywhere**
when it offers.

It also warns when an agent's connection names the file of one build where
your installation keeps a link that follows upgrades, such as Homebrew's
`Cellar/mash/VERSION/bin/mash` behind `bin/mash`: the connection works now,
but stays on that build after the next upgrade. The repair registers the
link instead. `mash init` and `mash services start` register the link
themselves when they were started through it or find it on your PATH.

To inspect a particular part of your setup, use the matching status command.

```sh
mash status                  # index and search readiness
mash status --installation   # history locations and agent connections
```

`mash status --installation` works even when the index is not ready. For an
error, look up its `error.kind` or a phrase from its `error.message` below.

## `mash: command not found`

Use the full path the installer printed, or add its directory to `PATH` in
the terminal you already have open. These commands use the default release
installer location.

```sh
export PATH="$HOME/.local/bin:$PATH"
mash --version
```

In Windows PowerShell, run the equivalent commands in your current window.

```powershell
$env:Path = "$HOME\.local\bin;$env:Path"
mash --version
```

If you chose a different install directory, use it in place of `.local/bin`.
For `cargo install`, the usual directory is `.cargo/bin` under your home.
When `mash --version` prints a version, continue in that same terminal. To
make the change permanent, add the directory in your shell profile or to
your Windows user **Path** in Environment Variables. New terminals will use
that saved setting.

## The dashboard doesn’t open

Keep `mash dash` running and open the address it prints in a browser on the
same machine. If you already started Ragabond in another terminal, use the URL
from that terminal. If another program is using the address, ask Ragabond to
choose a free local port.

```sh
mash dash --listen 127.0.0.1:0
```

The `0` asks for a free port. Open the actual address Ragabond prints. If you need
a fixed port, use an available one such as `127.0.0.1:8791` instead.

If the page says the dashboard has not been built, install a release archive or
[include the dashboard in your source build](install-methods.md#include-the-web-dashboard).

## Qdrant connection failed

Run `mash doctor` and `mash status` to distinguish a failed connection to
Ragabond from a search dependency failure.

For a service that runs without containers, `mash doctor` names the program
that keeps exiting and the log it wrote. Read the newest lines of the logs,
then start the service again: a start tries every program afresh.

```sh
tail -n 100 ~/.mash/service/native/logs/server.log
tail -n 100 ~/.mash/service/native/logs/postgres.log
tail -n 100 ~/.mash/service/native/logs/qdrant.log
mash services start
```

If the start says the server exited and another program uses its port, set
`MASH_PORT` in `~/.mash/service/.env` and start again.
[Change the port](local-search.md#change-the-port)

For a service in containers, open the Compose directory on the service host
and inspect the services.

```sh
docker compose ps
docker compose logs --tail 100 mash postgres qdrant
docker compose up -d --wait
```

Check the configured service URL and machine token if Ragabond itself is
unreachable. For Qdrant failures, the HTTP and gRPC addresses in the server
configuration must reach the same Qdrant 1.20+ instance. The supplied Compose
configuration sets both addresses on its private storage network.

Retained chats and exports use PostgreSQL. Search readiness also depends on
Qdrant and a completed view refresh. After repairing a failed ingestion or
refresh, run `mash index` on the source machine and check the result.
For a view rebuild from retained history, use the service's replay procedure.
Keep existing storage and inspect the reported error before changing volumes.

See [service setup](local-search.md) and
[Compose operations](../deployment/compose/README.md).

## The Ragabond service does not start or stops by itself

`mash doctor` says whether the service answers and, for a service that runs
without containers, which of its programs keeps exiting.

| What you see | What to do |
| --- | --- |
| `mash services start` asks for Docker or Podman on Linux or an Apple-silicon Mac | The service on this computer was set up in containers, by Mash 0.4 or with `--runtime docker`, and stays there. Start Docker or Podman, or [move it to the native runtime](upgrades.md#move-a-container-service-to-the-native-runtime). |
| The start says the service "was set up with" another runtime | `--runtime` named a runtime other than the service's. Run `mash services start` without it. [A service keeps its runtime](local-search.md#a-service-keeps-its-runtime) |
| The start says the service cannot run without containers on Windows | Run `mash services start` without `--runtime native`, with Docker or Podman installed. |
| The service start says Ragabond supports macOS on Apple silicon only | This is an Intel Mac, which Ragabond does not support with any runtime. Run the service on an Apple-silicon Mac, Linux or Windows. |
| A download fails or "is not the pinned" build | Check that this computer reaches github.com and run the command again. Nothing is installed from a download that does not match. |
| PostgreSQL "was downloaded and does not run on this system" | Nothing was set up. Run the service in containers with `mash services start --runtime docker`, and [report it](#get-help). |
| The service is gone after you log out of a Linux machine, or after it restarts | systemd stops a user's services at logout. Run `loginctl enable-linger`. [Starting at login](local-search.md#starting-at-login) |
| The service is gone after a restart in a container, CI job or sandbox | There is no service manager to start it. Run `mash services start`. |
| Insights says to upgrade the Ragabond server | [Upgrade the service](upgrades.md#move-from-the-separate-insights-runtime) on the computer that runs it. |

## The service is slow

Run the slow SQL query again with `MASH_TRACE=1` to capture its request
timing. This example checks the path to the history database and returns
one zero count.

```sh
MASH_TRACE=1 mash query --sql 'SELECT count(*) AS ready FROM chats WHERE false' 2>mash-trace.jsonl
```

Enable `MASH_TRACE=1` in the environment that starts the Ragabond server as well.
For a native service, the server writes to `~/.mash/service/native/logs/server.log`.
For Compose, read `docker compose logs mash`. Find the same `trace_id` in
the client's `shared_http_request` and the server's `http_request` spans.
The server's `analytics_phase` spans show how much of that request went to
the queue, reader connection, provenance, coverage, or the result statement.
Queue and network waits can overlap with other requests, so read the phases
within a single trace. The trace carries timings and error kinds without the
SQL or query results.

The service's PostgreSQL keeps statistics on the statements it runs. On the
computer that runs the service, list those that took it the most time since
they were last reset (a `forget`, a usage clear or a restart that lost them):

```sh
# Native service on this computer
set -a; . ~/.mash/service/.env; set +a
MASH_DATABASE_URL="postgresql://mash:$MASH_POSTGRES_PASSWORD@127.0.0.1:$MASH_POSTGRES_PORT/mash" \
  mash-server --server-config ~/.mash/service/native/server.toml --top-statements
# Compose service, from its directory
docker compose exec mash mash-server --server-config /var/lib/mash/server.toml --top-statements
```

It prints each statement's calls, total and mean time, rows and blocks read,
with PostgreSQL's text, whose values are replaced by `$1`, `$2` and so on.
Treat the output as private history all the same: it can name tables and
columns of a query someone wrote. It does not migrate or change anything, and
runs beside the serving service. Pass a number for more than 20, up to 50.

To see why an analytical query is slow, set a threshold in the service's
configuration (off by default, 100 to 120000 milliseconds) and restart it:

```toml
[diagnostics]
explain_analytics_over_ms = 10000
```

PostgreSQL then logs the plan of each analytical query that takes longer, in
its own log: `~/.mash/service/native/logs` for the native service, `docker
compose logs postgres` for containers. The plan carries the query's text but
not its parameters, and no per-step timing. Remove the setting when you are
done and delete what it logged: a forget does not reach that log.

For a slow search, look for `qdrant_native_query` and `qdrant_native_http`
in the server trace. Those spans identify the query mode and separate the
client's request and response work from the time Qdrant reports. Compare that
time with Qdrant's optimizer activity and request histograms in its local
[`/metrics` and `/telemetry` endpoints](https://qdrant.tech/documentation/ops-monitoring/monitoring/).
Use the service's private connection to Qdrant.

## Nothing is indexed yet

Run setup. On a computer with no service configured it starts the
[Ragabond service](installation.md#start-the-mash-service) here first; to use one
running elsewhere, configure this machine's connection before you do.

```sh
mash init
mash index
mash list-chats
```

If setup already saved your settings, run `mash index` directly. Its final
result reports accepted work and any upload or source failure.

If setup found no coding-agent chats, save a conversation in a supported agent
and run `mash init` again. For existing histories, use
`mash status --installation` to inspect detected locations and review the
[selected agents](installation.md#connect-your-histories). For older chats,
check the [history range](indexing.md#add-older-history).

## My agent cannot find Ragabond

Check the agent you want to use. For Claude Code, run:

```sh
mash status --installation --agent claude-code
```

Use `--agent codex` for Codex. For Copilot CLI, see [checks for your Ragabond version](agents.md#confirm-the-connection).
Follow the report's `next_action` if it gives a repair. You can keep searching in the dashboard
while you [set up the agent connection](agents.md#connect-claude-code-codex-or-copilot).

Restart the agent after setup, a repair, or a binary or plugin upgrade; an open
chat keeps its old connection. To test a fresh connection:

```sh
mash status --installation --agent claude-code --probe
```

A successful probe checks a new MCP process, not a chat that is already open.
See [agent setup](agents.md).

## Search returns no results

Start by [checking whether the chat is listed](find-missing-chat.md). If it is,
follow the guide’s [query and filter checks](find-missing-chat.md#the-chat-is-listed-but-search-finds-nothing).

## Models are missing

**You see:** “semantic models are not installed” (`model`), or
“related-discussion needs semantic search, which this configuration turns off”
(`usage`).

Search by meaning is optional and needs downloaded models. Word and phrase
search works without them:

```sh
mash search 'auth_token' --intent exact-mention
```

To search by meaning, [install the models](indexing.md#install-the-models)
and [build search data](indexing.md#build-search-data). Model installation
leaves your current settings in place. If you already use Ragabond, the guide
shows how to enable indexing by meaning in those settings.

## Embedding failed during indexing

The service reports a failed search refresh when its embedding assets are
missing or a configured worker fails. Inspect the service logs and model
configuration. Retained history remains available through transcript reads.

Install the configured models on the service host, check the mounted model
directory, then retry indexing or replay the service views. Query embeddings
also need models on the client where semantic search runs. See
[semantic search setup](indexing.md#enable-semantic-search).

## New chats are missing or search is behind

**You see:** recent conversations missing, or `search-not-ready`.

On the computer where the agent saved the chat, run:

```sh
mash index
```

When indexing finishes, choose **Check for updates** at the foot of the
dashboard's rail. If the button is missing, reload the search page.
For a chat from another computer, [check that it was uploaded](synchronization.md#across-machines).

- “search is catching up with new history”: an index pass is running. Retry in
  a moment.
- “search is behind the stored history and nothing is refreshing it”: run
  `mash index`.

The agent plugin starts a catch-up index when a session begins, at most once
every ten minutes. For continuous updates, see
[keep history up to date](synchronization.md).

If the chat still doesn’t appear after refreshing, [check its original
machine, history range, and agent](find-missing-chat.md).

## A chat still shows what an older release read

Ragabond skips a chat whose files have not changed since it last read them. When
an upgrade changes how an agent's history is read, for example which folder a
chat is filed under, chats indexed before the upgrade keep the old result
until they change. To apply it to everything now:

```sh
mash index --reread
```

Chats that come out the same keep their search data, so this is quicker than a
first index. Add `--provider codex` to limit it to one agent.

## Search views are missing or stale

Run `mash status` to inspect the service's retained revision and search
readiness. Upload missing or failed native sources with `mash index`.

The service operator can rebuild views from retained PostgreSQL history with
`mash-server --replay-views`. With Compose, add the argument to the service
command, restart it, and inspect its logs and status. Follow the
[Compose view activation procedure](../deployment/compose/README.md#semantic-search).
Replaying retained history preserves the source machine's ingestion coverage.

## The index schema is older or newer than Ragabond

Follow [upgrades and backups](upgrades.md). Keep a PostgreSQL backup and the
matching service configuration before changing the service binary. Migrations
run during explicit service startup. Readiness checks leave schemas untouched.

A newer schema requires a compatible service release. For an older SQLite
installation, preserve its files and follow the legacy transition guidance.
Changing schema numbers bypasses validation and can corrupt the history.

<span id="indexing-is-busy-incomplete-or-shared-pending"></span>
## Indexing is busy, incomplete, or waiting to upload

- **Busy** means another client ingestion pass owns this machine's delivery
  state. Let it finish or stop its watcher, then retry.
- **Incomplete** means a source could not be read or committed. Correct the
  reported cause and run `mash index` again.
- **Waiting to upload** means the service has not acknowledged all queued
  work. Check its URL, machine token and readiness, then retry.

Keep the machine's ingestion state across retries so the client can reconcile
acknowledgements. All history searches use the configured service.
`--local` selects this machine's retained history there.

## Get help

[Open a bug report](https://github.com/ragabondhq/ragabond/issues/new?template=bug_report.yml)
for problems with installation, setup, or everyday use. Include your operating
system, how you tried to install Ragabond, the step that failed, and what you
expected to happen. If `mash --version` works, include its output. An installer
error is enough to start a report if Ragabond never installed.

GitHub issues are public. Share just the relevant error or a short excerpt from
[`mash doctor`](#check-what-ragabond-sees). Remove any private paths, addresses,
chat text, or credentials. Use made-up chat text if an example is needed.

If you think Ragabond exposed private history, bypassed sign-in, or shipped a
package with the wrong checksum, use [GitHub's private reporting form](https://github.com/ragabondhq/ragabond/security/advisories/new).
See [what to include in a security report](../SECURITY.md#report-a-vulnerability).

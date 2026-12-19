# Developer fleet deployment

Start the history service with the [Docker Compose stack](compose/README.md).
It runs Mash, PostgreSQL and Qdrant with separate credentials,
health checks and persistent volumes. The developer fleet tools manage the
clients that upload history and the explicitly configured server targets.

Ansible owns fleet selection, platform builds, API-first installation, required
service updates and readiness checks. `mash-fleet` is the Rust command-line
entry point; its internal MCP probe checks installed history and performs
explicitly requested refreshes. It delegates orchestration to these playbooks.

The developer controller uses the canonical private TOML inventory shown in
[fleet.example.toml](fleet.example.toml), passed with
`mash-fleet --fleet-config /private/mash-fleet.toml status --all`. The runner
generates its Ansible JSON inventory from that file; do not maintain a second
YAML inventory for the same setup. The YAML workflow below remains available
separately. The dashboard's services configuration controls only the computer
where it runs; developer fleet operations stay in these command-line tools.

In the TOML inventory every `[[machines]]` entry is a computer. A shared server
is declared as one of its machine's `[[machines.services]]` (`kind = "server"`);
adding a `deployment` table with its `preflight`, `install`, `verify` and
`replay_views` commands makes it a fleet target named by the service `id`.
Machines that publish to it name that `id` in `deployment.requires`. A machine
that only hosts the server sets `history = false`. The generated Ansible
inventory still places each server in `mash_api` under its service `id`, with
its machine's connection, so the playbooks and target names are unchanged.

Build the controller with `cargo build --release -p mash-fleet`. Run it from a
Mash checkout, or pass `--repository /path/to/mash` after the subcommand. It
requires Bash, Git, jq, flock, timeout and uv on the controller; uv installs the locked Ansible
runtime. The CLI passes its own executable to Ansible for MCP probes. For direct
`tools/fleet.sh` use, set `mash_fleet` in the private inventory to the controller
binary's absolute path (replacing the old `mash_probe` setting).

```bash
mash-fleet status --all
mash-fleet doctor --all
mash-fleet deploy xenia-network-mash-server xenia
mash-fleet sync xenia
mash-fleet watch start --all
mash-fleet watch status --all
mash-fleet watch stop dev-macbook
mash-fleet logs dev-macbook
```

`doctor` asks each machine to run `mash doctor` on itself and prints what it
found that is not `ok`: the cause and the command that repairs it. It adds the
one thing only the controller can tell, whether the installed build is the one
this checkout releases. Unlike `status`, a failing machine does not stop the
run: every selected machine is examined. It reads only. `tools/fleet.sh doctor
TARGET...` is the same operation; it is not available through `--fleet-config`.

`--all` selects eligible hosts from the inventory, including child groups:
history hosts for sync and watchers; API hosts for replay; both
for deployment and readiness checks. It cannot be combined with named targets.
Offline machines have separate skipped reports; a skip does not mean the
requested operation took place. Unknown names and host patterns are rejected.

Watcher management is opt-in per history host: set `mash_watch_enabled: true`
and `mash_watch_launcher` to an installed absolute executable path. The launcher
must load that node's configuration and credentials, then **exec**
`mash index --watch`. Paths currently accept letters, numbers, slash, dot,
underscore and hyphen. Credentials belong in the launcher environment or
private configuration, never in the unit or command-line arguments.
Ansible runs supervisor commands as its connection user; configure SSH for
remote hosts rather than a controller-local connection.

Start installs a user systemd unit on Linux or a LaunchAgent on macOS and enables
login startup. The macOS user must have a GUI login session. Linux user services
normally stop at logout unless that machine separately enables lingering.
Failed processes restart after a delay. Starting an already-running watcher
does not restart it; changed launcher settings take effect after an explicit
stop/start. Stop disables login startup as well as stopping the process.
A deployment replaces the binary but leaves a running watcher on the old one,
which then refuses new writes. End each watched host's `mash_install` with a
step that restarts its supervisor job when one exists (`systemctl --user
try-restart mash-index-watch.service`, or `launchctl kickstart -k
gui/$(id -u)/dev.mash.index-watch`).
These operations do not install Mash, download models, or change indexing
configuration. Starting the watcher does trigger its normal initial indexing.

`watch status` reports supervisor state with readiness marked `unchecked`.
Use `status` to check the installed build, service connection, upload queue
and search readiness over MCP. Pending uploads or stale search views prevent
a ready result. `logs` returns
the last 100 log lines; output and private reports may contain sensitive history
or paths. macOS logs use `~/Library/Logs/mash-index-watch.log`; configure rotation
locally for long-running installations. Watcher commands never retry failed
supervisor mutations automatically.

The dashboard can manage the same installed supervisor targets: configure
`manager = "systemd_user"`, `unit = "mash-index-watch.service"` on Linux;
on macOS use `manager = "launchd"`, `unit = "dev.mash.index-watch"` and the
absolute `plist` path under `~/Library/LaunchAgents`. This shares the service
identity while keeping browser access within the dashboard's explicit TOML
allowlist. After a fleet stop removes the macOS login plist, use fleet start to
install it again before starting it through the dashboard.

Builds produce separate `mash` and `mash-server` executables at the same version.
Install `mash` on history clients and MCP hosts. For the Compose service,
replace `deployment/compose/bin/mash-server` with the intended Linux build,
then run `docker compose up --build --wait` from that directory.
The service configuration supplies PostgreSQL writer and analytical-reader
credentials, plus Qdrant endpoints. Clients receive only their Mash connection
and bearer token.

A manually supervised server starts with
`mash-server --server-config /absolute/path/to/server.toml`.
Its supervisor must provide both PostgreSQL connection variables and the
configured Qdrant credentials. The [Compose configuration](compose/server.toml)
shows the required fields.

### Windows machines

A Windows machine builds its own release unless the inventory gives the
`windows` platform a `mash_artifacts` entry (see Deploying built artifacts),
and every step is a command the controller runs over SSH.
It needs OpenSSH Server, Git, Rust installed with rustup (it downloads the
compiler `rust-toolchain.toml` pins on the first build) and the Microsoft C++ build tools,
Node.js and pnpm, a checkout of the published repository, and a `C:\tools\logs`
folder. Give the inventory a `windows` build and the machine a preflight and
an install:

```toml
[builds]
windows = [["bash", "tools/build-dev-windows.sh", "winbox", "C:\\mash-src"]]

[[machines]]
id = "winbox"
platform = "windows"

[machines.deployment]
requires = ["xenia-network-mash-server"]
preflight = [["ssh", "-o", "BatchMode=yes", "winbox", "exit"]]
install = [[
  "bash", "tools/install-dev-windows.sh", "winbox", "C:\\mash-src",
  "C:\\Users\\me\\.cargo\\bin", "mash-index-watch", "mash-dashboard",
]]
```

`build-dev-windows.sh` checks out exactly the controller's revision there,
which must already be pushed, builds the dashboard and both binaries, and
leaves them staged. `install-dev-windows.sh` stops the named scheduled tasks,
because Windows will not replace a running program, swaps the binaries in,
keeping the previous ones beside them, and starts the tasks again.

A Windows watcher is the scheduled task `mash-index-watch`. Give the machine a
watcher whose launcher is a script or program on it:

```toml
[machines.watcher]
launcher = 'C:\tools\mash-watch.ps1'
home = 'C:\Users\me'
allow_control = true
```

Starting it registers the task to run at startup under the SSH account,
whether or not anyone is signed in, and starts it; an unchanged running task
is left alone. Stopping it stops the task and disables its startup. The
launcher sets whatever the watcher needs, such as the node token, then runs
`mash index --watch`.

Canonical runners select and synchronize the locked controller runtime in
`/home/james/scratch/mash-artifacts/ansible-venv`. Set `UV_PROJECT_ENVIRONMENT`
to override that private location; no manual setup is required. Copy
`inventory.example.yml` into a private inventory; node/server settings remain TOML.
Set `MASH_DEPLOY_INVENTORY` to that inventory (default
`~/.config/mash/dev-inventory.yml`) and `MASH_DEPLOY_LOGS` to private reports
(default `/home/james/scratch/mash-artifacts/dev-jobs`).

```bash
bash tools/fleet.sh preflight xenia-network-mash-server xenia
bash tools/fleet.sh deploy xenia-network-mash-server xenia
bash tools/fleet.sh check xenia-network-mash-server xenia
bash tools/fleet.sh sync xenia
bash tools/fleet.sh replay-views xenia-network-mash-server
```

### Deploying built artifacts

A deployment installs binaries that CI already built whenever it can, and
compiles only when it cannot. The install steps, service
restarts and readiness check are the same either way. The download is put
where the platform's source build would have left its binaries, and the
inventory's `mash_install` commands run unchanged.

A commit's CI build is compiled without link-time optimization, which makes
it quicker to build and a few percent slower to run than a release of the
same commit (indexing 1 to 2%, searching 3 to 6%, measured on Linux). A
published release and a source build are compiled with it.

```bash
bash tools/fleet.sh deploy xenia-network-mash-server xenia                   # this commit's CI build, else compile
bash tools/fleet.sh deploy --release v0.2.5 xenia-network-mash-server xenia  # a published release's assets
bash tools/fleet.sh deploy --source-build xenia-network-mash-server xenia    # always compile
```

To pin an operational rollout, pass `deploy --commit FULL_SHA TARGET...`
from a clean deployment checkout at that exact commit. The launcher rejects
short or unknown SHAs, commits absent from the fetched `origin/main` history,
and mismatched or dirty checkouts before accessing the inventory or looking
for artifacts. It never switches or cleans your checkout. Fetch and prepare
the deployment checkout first; older landed commits can be selected for rollback.

- **A commit on main.** The `Dev artifacts` workflow builds `mash` and
  `mash-server` in the release profile for Linux x86_64 and aarch64, macOS
  arm64 and Windows x64 while the commit is in the merge queue, with the release workflow's own
  build steps (`.github/workflows/build-binaries.yml`), unsigned, and keeps
  them for 14 days as `mash-<target>-<commit>`. `deploy` downloads the artifact
  for exactly the checkout's commit (`gh run download`) and checks it against
  the `.sha256` the same job wrote. It uses the artifact only when that
  platform's build, smoke checks and packaging succeeded and `ci.yml` passed
  for the same SHA, since the download replaces the local build gates.
  The queue lands that SHA unchanged: there is no mapping to another build
  revision. Another platform may still be queued or have failed. Ordinary
  main pushes do not repeat the builds; a daily main run and immediate runs
  for dependency/compiler/profile changes keep the main-scoped caches warm.
  A manual `dev-artifacts.yml` run on main can rebuild a missing artifact.
  A release still compiles from nothing. See "The
  per-commit binary builds" in `docs/internal/development.md`.
- **A release.** `--release vX.Y.Z` downloads `mash-<target>.tar.gz` or `.zip`
  from the GitHub release and checks it against the release's `SHA256SUMS`.
  The tag must be the checkout's commit, because the readiness check expects
  the installed build to be the commit being deployed: check out the tag in a
  clean tree first. Right after `tools/release.sh` the deploy tree already is.
- **Falling back.** With no artifact (a commit that affects neither Rust nor
  the dashboard; a platform build still running, superseded while it waited,
  or expired; CI not passed; a platform the workflow does not
  build) the platform is compiled as before. The launcher says which happened
  for each platform on standard error, for example
  `Binaries: aarch64-apple-darwin: using CI build 123 of 0a1b2c3d4e5f` or
  `Binaries: ...: CI has no artifact build for 0a1b2c3d4e5f; building from source.`
- **Refusing.** A download that does not match its checksum, lists none, or is
  not a program for that platform stops the deployment before anything is
  installed. It never falls back to compiling over a bad download.

Tell the inventory where each platform's binaries belong with `mash_artifacts`,
beside `mash_builds`; a platform without an entry is always compiled:

```yaml
mash_artifacts:
  linux:
    asset: x86_64-unknown-linux-gnu
    mash: /persistent/target/release/mash            # what mash_install installs
    mash_server: /persistent/target/release/mash-server
  darwin:
    asset: aarch64-apple-darwin
    mash: /absolute/artifacts/mash-darwin-arm64
    mash_server: /absolute/artifacts/mash-darwin-arm64-server
  windows:
    asset: x86_64-pc-windows-msvc
    windows_host: winbox          # staged where install-dev-windows.sh reads
    windows_checkout: 'C:\mash-src'
```

The controller needs `gh`, signed in with access to the repository. The
artifacts hold `mash` and `mash-server` only: after changing the `mash-fleet`
crate, rebuild the controller's probe with `cargo build --release -p mash-fleet`.
The typed TOML inventory used by the developer `mash-fleet` controller has no
`artifacts` table yet, so deployments started there still compile.

After a history machine's install and readiness check, the deployment looks
for processes still running the binary it replaced. Name the installed paths:

```yaml
mash_processes:
  binaries: [/absolute/installed/mash]
  restart:                         # optional; see below
    - match: 'dash --bind 127.0.0.1:8790'
      start: /absolute/installed/start-dashboard
```

`tools/restart-stale-processes.sh` runs on the machine. A process counts when
its executable is one of those paths but no longer the file there (a
different inode on Linux; started before the file was put in place on macOS).
A systemd user unit or launchd job whose own process it is gets restarted
through its supervisor. Everything else is listed in the target's
`stale_processes` and left running: a `mash mcp` an agent started, a
`mash dash` in a terminal, a process inside another program's unit, a system
service. A hand-started process is stopped and started again only when a
`restart` entry's `match` is part of its command line. Development builds and
the desktop app's own engine live at other paths and are never touched. Run it
with `--dry-run` to see what it would do. Windows machines are skipped: their
installer already stops and starts the scheduled tasks.

A release deployment can also install the desktop app. Give a Mac

```yaml
mash_desktop_install:
  - [bash, tools/install-desktop-macos.sh, dev-macbook, '{{ mash_release_tag }}']
```

and `deploy --release` downloads the release's
`mash-desktop-macos-arm64.dmg`, checks it against `SHA256SUMS`, and on the Mac
requires that Gatekeeper accepts the app (`spctl -a -t exec`) and that it is
signed by team `JZ665W692Z`. It then quits the running app
(`io.getmash.desktop`), moves `/Applications/Mash.app` to `Mash.app.previous`,
copies the new app in and opens it. The previous app is removed once the new
one has started, and put back if it does not. An app that was not open is
closed again; one already at that version is left alone. Without `--release`
the step does not run: there are no desktop builds of unreleased commits.
Only macOS has an installer step so far.

`replay-views` invokes the API target's explicit `mash_replay_views` commands,
between its existing authenticated `mash_verify` checks. Configure that hook to
restart the owning service with the installed `mash-server --replay-views`,
wait for replay and certification, and restore normal startup settings. This
operation accepts only API targets and rebuilds search views from canonical
PostgreSQL history. Replay may keep the API unavailable
for a long time; retain private progress logs and verify freshness afterward.

Commit and push focused, validated changes without deploying each one. Deploy
at an explicitly requested release or agreed stable-batch milestone. Use
`just iterate 'test(changed_behavior)'` while developing; it runs formatting,
Clippy and selected regressions without broad acceptance or a release build.
`just validate-dev` validates a stable batch without building a release artifact.
Source/toolchain/input receipts survive commit identity and release-stamp changes;
the release build still stamps the current commit.

For a release, run preflight before broader release preparation, validate the
stable batch, commit/push, then deploy. Deployment repeats the fresh preflight
and reuses eligible validation evidence before stamping the release binary.

Both `preflight` and `deploy` check prerequisites before compilation: available
required APIs, configured lifecycle/release identity checks, authentication and
install access. All targets declare read-only `mash_deploy_preflight` commands.
For a Compose server, configure those commands to check the stack and its
authenticated API before replacing the container image.
Preflight success reports `deployed: false`.
Failure blocks all builds and installations. Existing service-manager/PID
mismatches must be repaired through the owning lifecycle tooling.

The launcher invokes the existing locked Runner runtime, serializes jobs and
prints per-target outcomes. Inspect its private reports for readiness and errors.
Unknown targets and missing API dependencies fail; offline targets are skipped.
Default rollout selects xenia-network-mash-server and xenia. Include Macs only when requested
or known available. Builds run once per selected platform.

## Service upgrades and history

The candidate server supports an internal `--deployment-gate PATH` hook for
the native rollout controller.
It reads a private, bounded JSON receipt before opening storage: the candidate
revision, operation ID, random probe token and `pending` or `active` phase.
A pending candidate applies startup migrations but refuses normal requests and
holds annotation, usage and roster workers. Only `GET /v1/freshness` carrying
`x-mash-deployment-probe` with the receipt's token can proceed to normal machine
authentication. The token grants no access to other routes.

The controller must durably promote the matching receipt before work resumes.
Missing, malformed or changed receipts never release a pending candidate;
activation is one-way for a running process. Restart reads the durable receipt
again. A lost promotion reply must therefore be resolved from that receipt,
never by restoring a pre-promotion snapshot. This hook alone does not implement
the cold backup, one-minute health deadline or automatic rollback.

Native controllers stage that receipt with `mash __service-stage-deployment
SERVICE_DIRECTORY FULL_REVISION OPERATION_ID` after stopping and backing up the
service. The operation ID is 32 lowercase hexadecimal characters. Staging holds
the owner's lock, requires a valid stopped state for the owner and every child,
and refuses to overwrite an unresolved deployment or repeat its current operation ID.
It generates the probe token privately; its response never contains that token.
The persistent `native/deployment` directory makes every subsequent owner pass
the gate path, including after a restart. A directory without a valid receipt
fails closed. The hook neither starts nor activates the candidate; normal
`services start` readiness remains unavailable while validation is pending.
Pending candidates also refuse search replay, which can incur embedding costs.

The matching internal hooks `__service-probe-deployment`,
`__service-activate-deployment` and `__service-inspect-deployment` take the same
directory, full revision and operation ID. Probe makes one authenticated request
with a five-second timeout and a one-MiB response limit. The successful server
response must identify that revision and operation; this machine's metadata and
lexical artifacts must be ready, along with dense artifacts when configured.
Another machine's stale history does not fail this local deployment check.
Probe does not activate. Activate checks again and durably promotes the receipt
under the deployment lock. Inspect reads the decision without a network request;
an already-active activation returns that same decision without repeating work.
An active decision records committed admission; use Probe separately to check
the server's present health.
Neither response includes the probe token. A failed or ambiguous activation
must be inspected before considering rollback: an active decision forbids
restoring the older snapshot. These hooks do not implement fleet orchestration
or its overall one-minute deadline.

For a native service on the Linux controller itself, replace that host's
`mash_install` commands with `mash_native_rollout`. Keep its read-only
`mash_deploy_preflight` checks and the Linux `mash_artifacts` locations:

```yaml
mash_native_rollout:
  service: /home/operator/.mash/service
  launch: /home/operator/.local/bin/mash
  releases: /home/operator/.local/lib/mash
  watcher: mash-index-watch.service
  dashboards: [mash-dash.service, mash-eval-dash.service]
```

The launch path must already be a symlink to a two-binary release directory.
Every named watcher and dashboard must have a loaded, persistent systemd user
unit file, including an inactive unit. A `systemd-run --user --collect` unit
disappears on stop and cannot be restarted from its name, so the controller
refuses it before stopping any supervisor. Install its definition in the user's
systemd configuration first; a runtime definition under `/run` is not enough.
The controller checks systemd's `LoadState`, `Transient` and `FragmentPath`,
including the resolved unit-file path, and never reconstructs `ExecStart`.
The canonical deployment playbook supplies the validated artifact paths and
full source revision; the controller checks the candidate's reported build and
stages an immutable copy. Its private job records the operation, original
pointer, supervisor state and command outcomes. A job is never reused.

On Linux the playbook installs and reloads a watcher stop policy before the
controller runs. It sends SIGINT to the main watcher, including older binaries,
waits without a systemd stop deadline and disables SIGKILL escalation. New
watchers also drain on SIGTERM. The controller checks the effective policy and
exact supervisor state before stopping anything; deactivating is refused even
though systemctl returns the same exit code as inactive. Its bounded stop
observation may time out, but never kills the watcher or advances to backup:
the old service stays running while the admitted pass drains. After draining,
the old service must pass readiness before checkpoint or backup.

Before stopping anything it checks the live database and rehearses pending
migrations on a fresh clone. Native preflight refuses a missing or older-major
PostgreSQL database, an unfinished major upgrade, or missing pinned dependency
programs: those require a separate dependency-maintenance operation. It then
stops the watcher before dashboards, checkpoints, stops the service, backs it
up, stages admission and switches the pointer. The candidate has a one-minute
health window; only a verified durable activation permits normal traffic and
background work. A lost activation reply is resolved from the receipt, never
by assuming rollback is safe.

A completed checkpoint failure restores the previously active supervisors while
the old service keeps running. A completed backup failure restarts that same
service and its supervisors, after checking the original launch pointer and
build. A timeout, interrupted command or failed stop leaves recovery for
inspection because the controller cannot establish a safe restart point.

An uncommitted unhealthy candidate is stopped and its preparation is allowed
to drain before restoration. The controller checks admission again, restores
the backup and old pointer, finalizes, starts the previous service and restores
the previously active supervisors. It reports the deployment as failed even
when rollback succeeds. Stop and preparation may take longer than the health
window; the controller never restores underneath them. An uncertain operation
stops the workflow with its private logs retained for inspection. Run
`just native-check` before production use: its disposable PostgreSQL/Qdrant
stack exercises a candidate that changes the database and fails, verifies
restoration of schema, history and search, then checks HTTP admission and
successful promotion. Only supervisor commands are stand-ins.

The final MCP probe checks the machine named by its authenticated connection:
metadata and word-search artifacts must be ready, and dense artifacts must be
ready or explicitly disabled. It also checks upload delivery, the installed
contract and build, and smoke searches. Another machine's stale history does
not reject this machine's deployment; it remains visible in ordinary status.

`mash __service-backup-deployment SERVICE_DIRECTORY NEW_JOB_DIRECTORY
PREVIOUS_MASH PREVIOUS_REVISION CANDIDATE_REVISION OPERATION_ID` makes the cold rollback copy
after the old service stops, before staging the candidate. Both revisions must
be full lowercase commit IDs. It holds the native start, deployment and owner
locks, refuses a pending earlier deployment, and copies the whole service into
a new private job outside that service. PostgreSQL, Qdrant, server and Insights
state, configuration and installed dependency programs are included. `PREVIOUS_MASH`
names the existing launch path, such as the symlink in the user's `bin` directory.
It must resolve to `mash` in a release directory containing only the two regular
executable files `mash` and `mash-server`. The job retains a verified copy of
that directory, its inventory and the launch path in its format-2 backup receipt.
The controller restores the executable files and release pointer when needed;
the restore hook below replaces only the service tree. The three live lock
files are excluded: restoration must preserve their inodes.

The hook checks free space with 64 MiB of headroom, rejects special files and
storage links outside the data tree, and bounds traversal depth and entry count.
It copies links without following them, preserves executable permissions, and
flushes copied files and directories. A BLAKE3 inventory covers paths, file
types, permissions, lengths, contents and link targets; the copied tree is read
again and compared before `backup.json` changes from `copying` to `ready`.
An existing job is never overwritten, and a failed copy stays private with its
unfinished receipt.

`mash __service-restore-deployment SERVICE_DIRECTORY JOB_DIRECTORY
PREVIOUS_REVISION CANDIDATE_REVISION OPERATION_ID` restores that verified copy
only while the candidate's matching deployment receipt is still pending and
the entire native service is stopped. It holds the same three locks and checks
the backup's original service path, revisions, operation and inventory before
changing data. It writes `native/restore.json` before restoration and preserves
that file and the lock inodes while replacing the service tree. The backup is
retained. A failed or interrupted restore leaves startup blocked; a repeated
restore is refused, rather than guessed safe.

Successful restoration changes that receipt to `restored` but keeps startup
blocked. After putting the previous executable pair and launch pointer back,
the controller calls `mash __service-finalize-rollback SERVICE_DIRECTORY
JOB_DIRECTORY PREVIOUS_REVISION CANDIDATE_REVISION OPERATION_ID`. Under the
same stopped-service locks it checks the restored receipt, retained backup,
exact executable inventory, resolved launch pointer and unchanged restored
service inventory before durably removing the blocker. It does not start the
service. Failure leaves the blocker in place, except an uncertain filesystem
flush after removal; inspect that outcome rather than blindly repeating it.
The earlier development format-1 backups lack executable identity and are refused.
Invoke these internal hooks through the staged candidate's absolute `mash`
path, retained throughout rollback: after switching the launch pointer back,
the previous binary may predate the finalization command.
Partial-restore recovery requires inspection; these hooks must be used through
the controller's ordered workflow. The controller
must keep supervisors stopped, including those running older binaries that
predate the startup interlock.

Back up PostgreSQL and Mash's service-state volume before replacing the server.
Startup applies the embedded PostgreSQL migrations. Health checks read readiness
without changing database schemas. The `postgres_schema` field in
`mash --version-info` and `mash-server --version-info` identifies the schema
supported by that build.

Run the candidate `mash-server --server-config PATH --preflight-database`
with the service's configured environment before stopping the installed build.
It checks the existing migration ledger in a bounded read-only transaction,
rejecting unsupported versions, missing entries, unfinished migrations and
checksum mismatches. Its JSON lists the installed and candidate schemas and
pending migration versions. It does not apply or rehearse those migrations;
pending versions still need rehearsal against a fresh disposable database clone.
This command requires an existing installation, rather than provisioning an
empty database, and cannot be combined with startup mutations.

For native services, fleet tooling can invoke the candidate `mash` with the
internal arguments `__service-preflight SERVICE_DIRECTORY CANDIDATE_SERVER`.
This uses the service's existing launch environment without printing secrets
or putting them in shell arguments, checks the bounded response against the
shared report schema, and returns that report. It does not install binaries
or change the running service. Artifact verification must precede this step.

The internal native hook `__service-rehearse SERVICE_DIRECTORY CANDIDATE_SERVER
NEW_JOB_DIRECTORY` captures a fresh private PostgreSQL dump while the old service
serves, restores it into a uniquely named disposable database, verifies that its
ledger matches the source check, and runs the candidate's migration rehearsal.
It records a dump digest and durable phase receipts, removes the acknowledged
clone and dump on completion, and refuses to reuse a job directory. Failed
restores or migrations also clean up an acknowledged clone. An uncertain CREATE
or DROP stops deployment and leaves the receipt for inspection; it is never
retried automatically. Do not treat that receipt as a successful rehearsal.

After the watcher stops, `__service-checkpoint SERVICE_DIRECTORY` invokes the
service's installed PostgreSQL `psql` with a ten-minute bound. It issues CHECKPOINT
without stopping the database; a failure blocks the subsequent shutdown. Both
hooks use the native service's credentials without printing them or putting
them on the command line. They do not download programs.

`mash-server --server-config CLONE_CONFIG --rehearse-database` runs the real
startup migrations and backfills against an existing disposable clone, then
checks its resulting ledger. Its configured database name must be
`mash_deploy_rehearsal_` followed by 24 hexadecimal characters. That name is a
guard against accidentally targeting an ordinary installation, not proof of
the clone's provenance: deployment must create a fresh clone of the intended
live database and supply its address. The command does not create or remove
the clone. Keep the clone and any dump private and remove them after rehearsal.

Keep PostgreSQL major-version upgrades separate from Mash binary updates.
On Linux, the native owner keeps waiting if PostgreSQL's shutdown checkpoint
outlasts the command's observation deadline; it never kills PostgreSQL for
that timeout. The generated systemd unit also disables SIGKILL escalation.
A timed-out stop is a failed deployment gate, not permission to replace the
binary or start another database owner. Inspect the owner and PostgreSQL logs
and let the existing shutdown finish. A start that finds the old PostgreSQL
still shutting down refuses to launch a replacement.

Retain the previous backup and migration logs until the new service passes
authenticated history, search and analytical queries. Once a new binary has
accepted writes, recover the service forward using the retained state.

Qdrant search data is rebuilt from PostgreSQL with an explicit
`mash-server --replay-views` operation when needed. Ordinary client updates
preserve the client's upload queue so unfinished ingestion can resume.
Model downloads remain explicit.

The fleet probe verifies build and MCP contract identity, the service connection,
the client's completed upload queue and current search views. It runs bounded
word-search checks and semantic checks when the service's configured view
recipe enables them. Running MCP sessions switch to the upgraded build on
their next call; reload updated plugin instructions. Keep probe reports and exports private.

For data from an older SQLite installation, follow the explicit legacy import
procedure in [the upgrade guide](../docs/upgrades.md). Retain the original
database and a verified export until the service has accepted the history.
The current CLI's PostgreSQL schema metadata cannot establish an older SQLite
file's export compatibility.

Local gates are authoritative for a source build; hosted CI is optional there.
A deployment from a commit's artifact relies on that commit's CI run instead.
Validation includes probe
unit tests and real Ansible fixtures through `tools/test-ansible.sh`, plus fleet
lock, API rollback and build-gate regression scripts. `tools/test-fleet-artifacts.sh`
covers artifact deployment against a fake `gh`: checksum refusal, fallback,
stale processes and the desktop app swap.
# Full-history refresh after upgrades

When an adapter upgrade requires rereading older sources, run an explicit
full-history refresh. Set `mash_refresh_all_history: true` in its
private inventory and run the normal `fleet.sh sync` operation. Remove that setting
after repair to restore the ordinary refresh window. Read-only checks leave the history range unchanged.

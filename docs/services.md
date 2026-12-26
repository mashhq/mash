# Inspect and manage Ragabond services

Run `mash dash` and open **services** in the dashboard's rail. It shows
registered MCP and watcher processes, the dashboard and the configured Ragabond
service. Checks inspect readiness and compatibility without migrating storage.

The map connects agent histories and client ingestion to the Ragabond service,
which owns PostgreSQL history and Qdrant search. Choose a box for its details,
then **Full details** for diagnostics and configured controls. This page
inspects the computer running the dashboard. Histories from other machines
remain available in search and **machines**.

- A box's colour and text both give its state. A dashed box is unknown, or
  works but can't search because something it depends on is down.
- A line is solid when the connection works, red and dashed when a fault at the
  end it depends on breaks it, and grey and dashed when that end's state is
  unknown.
- The map shows only what is reported. The configured
  service's status gives its address, its group, every machine in the group
  and when each last uploaded history. The server's search index box says
  **Ready** once it has caught up with every machine, or names the machines
  it is still building for or catching up
  with. A server running an older Ragabond doesn't report this, so the box says
  so instead of guessing.
- Agent sessions on an older build show as **reconnect to update**, and an
  unsupervised watcher has no verdict. Neither counts against the machine;
  under agent setup the older sessions are one quiet line, such as "2 agent
  sessions still use an older Ragabond", since they update when those sessions
  restart.
- **Needs attention** lists each fault once, with what to do, and merges
  faults that share a cause and remedy, such as checks blocked by the same
  stopped service. A button such as **Start** appears where a control would fix it.
- **Every service on MACHINE** opens the full list: each service's status,
  process ID and controls, and notes on what the check covers.
- **Check again** refreshes the report. Nothing polls on a timer, so an old
  green result is not a current one.

This much needs no configuration. Controls for this computer's services are
opt-in and described from
[Enable service access](#enable-service-access) onward.

## Check this computer's agent setup

Under the selected machine's services, **agent setup** gives each ready agent
one line. Anything to do is a card that says what is wrong and the one fix;
agents needing the same fix share one card. **Details** lists every part of
each agent's integration, once, with what each check found and the build that
checked it. `mash status --installation` runs the same check on one machine.
The same section appears on the **Tools** page and on this machine's page.

- **Connection:** the agent has Ragabond registered as an MCP server.
- **Plugin** and **Skill:** the Ragabond plugin is installed and matches the Ragabond
  binary on that machine.
- **Hooks:** the plugin's hook scripts are present and unmodified.
- **Hook approval:** Codex only. Codex runs a plugin's hooks after you review
  them in its `/hooks` screen, and asks again when they change.

Ragabond only reads settings and files, so a part can read as present without
having run. An approved Codex hook is not a fault: only Codex can confirm it
matches the current hooks, so Details marks it as one only the agent can
verify and no card asks you to act. A machine running an older Ragabond cannot
report its setup: update it first.

When the plugin does not match the installed Ragabond, **Reinstall the plugin**
does what `mash init --yes --no-index` does, inside that machine's dashboard:
it finds each agent's CLI where your shell would, including the usual install
folders, and reinstalls the plugin through it. To update Ragabond itself, follow
the [upgrade guide](upgrades.md) and reopen the dashboard on the new release
before reinstalling the plugin. Restarting the agent is always left to you.
The steps by hand stay folded under the button and open when it cannot finish.

## Interpret status and schema warnings

A running process is not necessarily ready. Supervisor reports, Qdrant
readiness and shared-server checks are separate, and a successful endpoint
check does not certify every collection or client session. A machine's dot
reflects the most severe reported condition, including unknown checks.

Registered MCP and watcher reports include the running build and compatibility
evidence. A replaced executable or incompatible runtime needs a reconnect or
restart. A managed watcher can restart after its active pass completes.

Client runtime records are associated with their configuration. Older
unregistered processes may be absent. Service schema compatibility is checked
against the PostgreSQL schema supported by the server build.

## Enable service access

To add **Start**, **Stop**, **Restart** and **View log** for services your OS
supervisor already runs, list them in a separate, private TOML file. The
dashboard does not install units, so the named unit must already exist.

```toml
node = "xenia"

[[services]]
id = "watcher"
name = "Index watcher"
kind = "watcher"
manager = "systemd_user"
unit = "mash-index-watch.service"
allow_control = true
```

```sh
mash dash --services-config /private/mash-services.toml
```

One configuration names this computer and its supervisor targets. Remove
retired `[[machines]]` peer entries from older files before using them.

Only services with `allow_control = true` get controls.

- The service APIs have no browser sign-in. Anyone who can reach the dashboard
  can view and control its services.
- For remote access, bind explicitly with `--listen ADDRESS:PORT`, and only on
  a trusted private encrypted network such as Tailscale, or behind a correctly
  configured HTTPS proxy.
- Leave `token_env` unset on any dashboard you open in a browser. The browser
  cannot supply the bearer token and its requests would be refused.
- The request Host must match the dashboard's bound address. Cross-origin
  browser action requests are rejected.

## Supervisor targets and logs

Supported `kind` values for managed targets are `watcher`, `qdrant`, `server` and
`dashboard`. The serving dashboard cannot stop or restart itself. MCPs and
canonical history have no process controls.

| Manager | Existing target | Available controls |
| --- | --- | --- |
| `systemd_user` | User unit, for example `mash-index-watch.service` | Start, stop, restart |
| `systemd_system` | System unit accessible to the dashboard account | Start, stop, restart; no elevation prompt |
| `launchd` | User GUI-domain label; `plist` is required for control | Bootstrap, bootout, kickstart |
| `windows_service` | Service name | Start, stop, restart |
| `windows_task` | Scheduled task name in the root task folder | Start, stop |

- Names may use ASCII letters, digits, `_`, `-` and `.`, with no leading `-`.
  IDs must be unique.
- A dashboard accepts at most 16 supervisor targets on this computer.
- Unsupported managers and unverifiable states show **Unknown** with no controls.
- OS permissions still apply. Ragabond never runs sudo or installs a service.
- For launchd, add an absolute
  `plist = "/Users/you/Library/LaunchAgents/…plist"` path matching the label.

**View log** reads the last 100 journal entries for systemd. Other managers need
an absolute `log = "/private/path/to/service.log"`, of which the final 64 KiB
is read. Recognizable credentials are masked, but logs can still contain
private operational data. The API never accepts a log path from a browser.

PostgreSQL schema readiness comes from the configured Ragabond service. Its
database credentials stay on the service host.

## Actions, interruptions and recovery

Select a service, choose **Start**, **Stop** or **Restart**, and confirm the
named machine and service. Start is offered for stopped or failed targets; stop
and restart need a running one. A confirmation is rejected if the target's
configuration has changed since it was displayed.

**Recent activity** records each request and its result. An action succeeds
only when the requested process state is observed. Timeouts and unconfirmed
outcomes are **Unknown** and nothing retries automatically: check status and
history before requesting the action again.

Receipts live beside the service configuration in `FILENAME.operations/`. Keep
this directory across dashboard restarts. Closing the browser does not cancel an
action under way. If the dashboard exits before a result is recorded, the
receipt stays unknown. History shows the latest 100 receipts.

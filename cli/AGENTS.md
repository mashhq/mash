# Mash CLI

Read the root guide first. [The MCP guide](../crates/mash-mcp/AGENTS.md) covers the stdio boundary. [Native service instructions](../crates/mash-host/AGENTS.md) cover service internals.

Keep the CLI command surface limited to `init`, `index`, `search`, `list-chats`, `view`,
`status`, `doctor` (read-only: names what is wrong and the repair), `forget`, `query` (read-only), `export`, `import`, `models install`, `connectors` (install, update, enable, disable or restart local readers), `services start [--runtime auto|native|docker|podman|wsl]` (sets up,
upgrades and starts the Mash service on this computer, bound to loopback, with
generated credentials kept in `~/.mash/service`. A new service on Linux and
Apple-silicon macOS runs natively: pinned, SHA-256-verified PostgreSQL and
Qdrant builds downloaded by this command alone, and the `mash-server` beside
`mash`, as this user's processes under one owner process, the internal
`mash __service-owner DIRECTORY`, which is not part of the command line.
On Windows it defaults to Docker or Podman Compose from the files built into
the executable, as it does on Linux and Apple-silicon macOS when a container
runtime is named. `--runtime wsl` is an experimental Windows option using the
native Linux service in the WSL 2 distribution explicitly named by
`MASH_WSL_DISTRO` on first start. Intel macOS is not supported. The runtime is saved as `MASH_RUNTIME` and never changed or
mixed: history moves between runtimes only by `export` and `import`) with its
matching `services stop` (stops it; never deletes data),
`uninstall` (a plan unless `--yes`: removes Mash's
services, agent connections, index, models and configuration, never the executable,
the agents' own histories or files in `~/.mash` it did not create), `mcp`, and `dash`
(the local web dashboard: history is read-only but for the person's review of a memory that needs them and their project decisions; service management is opt-in),
with `dash remote` to keep it running behind a sign-in at a private Tailscale
address.

`init` is first-run setup, the one command for a new computer: it writes configuration
for detected histories, registers Mash with agent CLIs through their own commands, and
indexes; it never downloads models. The terminal review defaults to this
computer when no server is configured. Manual server settings are in
Customize setup, and `--join` remains available for scripts. When it is about to
index, no join string is given, the
configuration names no service but the one on this computer and none answers here, it does what `services
start` does first, interactively and with `--yes` alike: sets up or starts the service here,
which downloads the service's images the first time. It checks for a container runtime
before changing anything, never starts a service beside one configured elsewhere or with
`--no-index`, and `--no-services` forbids it. Only the terminal's `init` does this: the
dashboard's setup page never starts containers or downloads anything, and shows the command
instead. A terminal sees a start as four numbered steps read from Compose's `--progress json`
events, with the time so far; other output gets one line a step on standard error, and
Compose's own output is kept in `~/.mash/service/start.log`. Cursor is the one exception to "their own
commands", because its CLI has none for either step: `init` itself writes Mash's
own `mash` entry in `~/.cursor/mcp.json` and the folder
`~/.cursor/plugins/local/mash`, and nothing else of Cursor's. Do not extend
this to another agent.

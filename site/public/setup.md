# Set up Ragabond on this machine

You are a coding agent, and the person you are working with asked you to
install Ragabond. Ragabond is a local command-line tool and MCP server that indexes
their past chats with coding agents (Claude Code, Codex, GitHub Copilot,
Cursor, OpenCode, Antigravity) and lets them, and you, search those chats.
Ragabond is open source and self-hosted. The prebuilt releases include its browser
dashboard. Installation needs no Ragabond account.
The default service setup runs Ragabond, PostgreSQL and Qdrant together on this
computer: as ordinary programs of the person's user on Linux and
Apple-silicon macOS, and through Docker or Podman with Compose on Windows.
Intel Macs are not supported. It can also run on a private host the person controls. If a
connected agent looks up history, the messages it receives enter that agent's
context. See the [source](https://github.com/ragabondhq/ragabond) and
[privacy guide](https://ragabond.ai/privacy/).

Work through the steps in order. Read the JSON results from the installation,
indexing, and status commands to decide what to do next. Long commands also write
progress events to stderr, one JSON object per line: those are not errors and
not the result. Stop and tell the person when a step says to
ask them, or when a command fails in a way this page does not cover. Full
guides: https://ragabond.ai/installation/ and
https://ragabond.ai/troubleshooting/.

## Review the setup with the person

Identify the computer where your terminal runs. If it is remote, explain that
the loopback dashboard opens on that computer. For access from their own
browser, show the [private dashboard setup](https://ragabond.ai/dashboard/#open-it-from-your-phone-or-another-computer).

If they want to see Ragabond first, send them to https://ragabond.ai/demo/. It uses
sample chats and works before they install anything. Point them to
https://ragabond.ai/installation/#check-the-release-download if they want to
inspect the installers or check a release archive themselves.

Check whether Ragabond is already installed with `mash --version`. If the command
is missing from `PATH`, check `MASH_INSTALL_DIR` if set and the user's
`.local/bin` directory (`mash.exe` on Windows). Use the full path if needed.

For a new setup, explain these changes together before asking the person to proceed.

- Install the `mash` and `mash-server` programs for their user (no
  administrator rights).
- Start the Ragabond service with PostgreSQL and Qdrant on this computer, which
  downloads them on its first start, or use the person's existing Ragabond
  service. The service retains their canonical history.
- Read selected native histories, normally files or sessions updated in the
  last 90 days, and upload them to that service. Original files stay intact.
- Check that search is ready and show them how to find their first chat in
  the dashboard or terminal.

Use one review for the history range, service host and any agent
connections. Offer **Dashboard and terminal** as the default, and let them
choose which available agents to connect. Connecting uses those agents' CLIs
to edit their user settings and lets them retrieve excerpts into their
context. Use the choices the person has already given you.
If they already installed the Ragabond plugin, explain that enabled hooks can add
excerpts even without an agent connection. Point them to the
[plugin controls](https://ragabond.ai/plugin/#what-happens-without-asking).

If they only want one agent's history or a shorter range, send them to
https://ragabond.ai/privacy/#try-a-small-local-setup for the interactive choices.
For an existing install, run the read-only `mash status` first. If
`configuration.loaded` is `true`, summarize the current histories in
`configuration.providers`, the range in `configuration.index`, the configured service connection,
and the agent connections in `installation.clients`.
Describe any day limit in terms of when the files or sessions were last updated.

Explain which service receives history before indexing. A loopback service
stores it on the current computer, while a private remote service stores it on
that host.

- `--no-agents` skips new connections. If they want to use the dashboard
  without an agent that is already connected, show them how to
  [disconnect it](https://ragabond.ai/agents/#disconnect-an-agent).

Start with word and phrase search. If the person also asks for search by
meaning, explain the optional model download in step 3 and get their approval
for that download.

## 1. Install Ragabond

If `mash --version` worked in the review, continue to step 2.

For macOS on Apple silicon, Linux x86-64 and ARM64 (including WSL), or
Windows x64, check whether a release is published:

```sh
curl -fsSL -o /dev/null -w '%{http_code}\n' https://github.com/ragabondhq/ragabond/releases/latest/download/SHA256SUMS
```

In PowerShell, call `curl.exe` and write `-o NUL` instead of `-o /dev/null`.

If it prints `200`, install the prebuilt release.

macOS (Apple silicon) or Linux (x86-64 or ARM64), including WSL:

```sh
curl -fsSL https://raw.githubusercontent.com/ragabondhq/ragabond/main/install.sh | sh
```

Windows x64, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/ragabondhq/ragabond/main/install.ps1 | iex
```

On Linux the prebuilt binary needs glibc 2.34 or newer (Ubuntu 22.04,
Debian 12, RHEL 9 or later). On an older or a musl system the installer stops
and says so: tell the person, and do not expect a source build to work there
without a newer toolchain.

Both install to the user's `.local/bin` directory and verify the release
checksum. If that directory is not on `PATH`, call Ragabond by its full path for
the rest of this page, and tell the person to add the directory to `PATH`:
`export PATH="$HOME/.local/bin:$PATH"` in their shell profile, or in
PowerShell
`[Environment]::SetEnvironmentVariable('Path', "$env:USERPROFILE\.local\bin;" + [Environment]::GetEnvironmentVariable('Path', 'User'), 'User')`.
The installer prints the next commands with the path to the binary. Follow
this page's order and use the command for the person's choice in step 4.

If this check fails on a supported system, report the download error and link
to https://ragabond.ai/installation/. If there is no prebuilt release for the
system, build from source. To give the person a working browser dashboard,
follow https://ragabond.ai/install-methods/#include-the-web-dashboard. This
builds the web files first and then compiles Ragabond from the same checkout.
It needs Git, Node.js 24+ and Rust installed with rustup, which downloads
the compiler the checkout names. Ask before installing any missing tools.

If the person only wants terminal search and agent tools, use the shorter
source command. It produces a build without the dashboard.

```sh
cargo +stable install --locked --git https://github.com/ragabondhq/ragabond mash
```

Confirm:

```sh
mash --version
```

## 2. Start or connect the Ragabond service

Use an existing service when the person supplies its machine registration:
configure this computer with the service URL, group, machine ID and token using
[the connection guide](https://ragabond.ai/local-search/#connect-this-computer).
Keep credentials private and available to the client process.

Otherwise `mash init` in step 4 starts the service on this computer before
it indexes, so there is nothing to run here. What it needs depends on the
computer, so check before step 4 and tell the person about the download
first:

- **Linux (x86-64 or arm64) and Apple-silicon macOS:** nothing installed
  beforehand, and no Docker or Podman. The service runs without containers as
  programs of the person's user. The first start downloads pinned,
  SHA-256-verified PostgreSQL and Qdrant builds from github.com, about 140 MB
  on Linux and 120 MB on macOS, into `~/.mash/service/native`, and never uses
  or changes a PostgreSQL or Qdrant already on the computer. Where the user
  has a service manager (systemd user manager, launchd) the service is
  registered to start at login; in a container, CI job or sandbox without
  one it runs detached, and `mash services start` starts it again after a
  restart.
- **Windows:** it requires Docker or Podman with Compose, and
  the first start downloads about 0.6 GB of images: check that one of them
  answers (`docker info` or `podman info`). Both run on WSL 2.
- **Intel macOS:** not supported. Ragabond supports macOS on Apple silicon
  only; the installers and `mash init` stop and say so. Do not look for a
  workaround.
- **A computer whose service was set up by Mash 0.4 or earlier** keeps
  running it in containers, whatever the system, and needs Docker or Podman
  as before.

Setup writes generated credentials to `~/.mash/service`, starts the service
on loopback and saves this computer's token, so it needs no address. Its
standard error names each step as it ends and how long the start took, and
the JSON result of `mash services start` has `runtime`: `native`, `docker` or
`podman`. `mash services start` does the same by itself, and is how to start
a stopped service or upgrade it later. A service keeps the runtime of its
first start: do not pass `--runtime` to an existing service, and never move
or delete `~/.mash/service` to change it, because the history lives there or
in the container volumes its credentials belong to.

Insights runs in the Ragabond service and is available after setup.

If `mash init` answers `No Ragabond service is set up`, the installed release is
an earlier one: run `mash services start`, then `mash init` again. If
`mash services start` is not a command of the installed release either, follow
the repository's
[Compose guide](https://github.com/ragabondhq/ragabond/tree/main/deployment/compose).

For a service running elsewhere, check Compose health on its host and
`mash status` on the client. Resolve any
connection, authorization or schema error before starting native ingestion.

## 3. Optional search by meaning

Skip this for word and phrase search. If the person requested search by
meaning, this downloads local models (about 177 MB, more on Apple silicon and
Windows) from huggingface.co. Run it after they approve:

```sh
mash models install
```

Install compatible assets on the service host for dense view generation and on
the client for query embedding. Mount the service assets and activate its dense
recipe using the Compose guide. Follow
https://ragabond.ai/indexing/#build-search-data without replacing existing
provider or connection settings. Word search remains available with a lexical
recipe.

## 4. Index their histories

To search on your own from the dashboard or terminal:

```sh
mash init --yes --no-agents
```

With no service configured, this first starts the one on this computer (step
2); the JSON result's `service.outcome` says `installed`, `upgraded`,
`started` or `already_running`. Add `--no-services` only if the person does
not want a service started or downloaded on this computer.

If they chose to connect their installed Claude Code, Codex, GitHub Copilot,
OpenCode or Antigravity (`agy`) CLIs, or Cursor, as well, run `mash init --yes`. For specific agents, send them to the
[interactive setup guide](https://ragabond.ai/installation/#connect-your-histories).
If they chose Copilot CLI and installed v0.1.1-alpha or earlier, follow the
[manual Copilot connection](https://ragabond.ai/plugin/#github-copilot-cli).
OpenCode 2 or later is connected by 0.3.3 and later; its skills are
named `mash-…`. The plugin step needs network access, because
[OpenCode installs it as a package from GitHub](https://ragabond.ai/plugin/#opencode).
OpenCode 1 gets the search tools only.
Antigravity is connected by 0.3.3 and later too, and only where its
`agy` CLI is installed; its skills are named `mash-…`, and its
[recall is checked in the CLI only](https://ragabond.ai/plugin/#antigravity).
Cursor is connected by 0.3.3 and later as well, wherever Cursor is
installed, with or without its CLI. Tell the person first that for Cursor
alone Ragabond writes into the agent's own files, because Cursor has no command
for it: a `mash` entry in `~/.cursor/mcp.json` and the folder
`~/.cursor/plugins/local/mash`. Its skills are named `mash-…`, Cursor may ask
them to approve the `mash` server, and its session and file-read recall were
[checked in Cursor's CLI, not yet in the editor](https://ragabond.ai/plugin/#cursor).
On a fresh setup, both commands find saved chats in their usual locations and
use the default range described in the setup review. Both require the configured Ragabond service for indexing.

Read the result:

- `agents` lists connection attempts, the settings `files` involved and the
  `undo` commands. A `done`, `already-present`, or `replaced` MCP step means
  the connection is in place. Report these to the person. An empty `agents`
  list is fine for dashboard or terminal search.
- `index_error` means setup was saved but the first index failed. Fix the
  cause it names, then run `mash index`.
- `written: false` on a rerun means the existing configuration was kept. That
  is not a failure.

## 5. Check readiness and show how to search

```sh
mash status
```

Read `ready` to see whether service search is usable. If the person chose search
by meaning, look for `realized_mode` set to `hybrid`. If `installation` lists
unconfigured agents and has `next_action: null`, their connections are optional.
If `ready` is `true`, show them the first step for the build they have.

- With the dashboard, give them the command `mash dash` and tell them to
  open the address it prints, usually http://127.0.0.1:8790. In **chats**,
  they can search for a word they remember and open a result.
- With only the terminal and agent tools, show them
  `mash search migration --local --intent exact-mention`, using a word they
  remember in place of `migration`, and
  https://ragabond.ai/search/#your-first-search. If they want the dashboard too,
  show them https://ragabond.ai/install-methods/#include-the-web-dashboard.

For an existing install whose dashboard support is unclear, you can start
`mash dash --listen 127.0.0.1:0` in a temporary process, read the page at the
address it prints, and stop that process. A page that says the dashboard has
not been built means they have the terminal and agent tools build. Use the
full executable path in commands if needed.

If step 4 connected an agent, you can probe its connection in a fresh process.
For example, run `mash status --installation --agent codex --probe` for Codex.
An open chat still needs a restart to load the connection.

Continue to step 6 after these checks unless the person asked you to run their
first search for them. An agent connection gives them a way to ask for lookups
later.

### If the person asks you to run the first search

Search for a distinctive term from an older conversation, such as a function
name, error, or project term the person remembers. If you need a starting
point, list recent chats from an imported provider and open a result whose
title and date point to a conversation before this setup. Use that message
to choose a term. For example, with Claude Code history:

```sh
mash list-chats --local --provider claude-code --limit 10
mash search migration --local --provider claude-code --intent exact-mention
```

Use the actual provider and term from the earlier chat. Copy the matching
result's `lookup.view.id` into `mash view ID --context 3` and confirm that the
message comes from the earlier chat. The setup conversation can
appear in results too. An empty `results` list with no error means the search
found no match. Try a different word from the earlier chat.

If search says “Live indexing is inactive,” this is normal for manual
updates. Run `mash index` to pick up newer chats.

- Pass several words as one shell argument, for example
  `mash search 'log rotation'`. Word search checks for every word in any
  order. To require that exact phrase, use `mash search '"log rotation"'`.
- Word search matches whole words, so `rotating` does not find `rotate`. If
  search by meaning was enabled and indexing finished, use it for that query.
  `mash search "how do we rotate logs" --intent related-discussion`.

## 6. Tell the person

Report, in a few lines:

- what was installed and where;
- which agents were connected, which files were edited, and the undo commands;
- whether search is ready and how many chats and messages were indexed;
- which earlier message matched, if they asked you to run a search;
- how to start the dashboard or run the first terminal search for this build,
  and whether to restart any connected agent to load its Ragabond tools;
- how to review removal with `mash uninstall`, which previews what it
  would remove and keeps the original agent chats. See
  https://ragabond.ai/uninstall/.

## If something fails

Each error is JSON with a `kind` and a message that names the fix.

| `kind` or symptom                         | What to do                                                                          |
| ----------------------------------------- | ----------------------------------------------------------------------------------- |
| `mash: command not found`                 | Use the full path from step 1, or add the install directory to `PATH`.              |
| `usage` on a search                       | Put a query of several words in quotes.                                             |
| `qdrant-unavailable`                      | Follow the connection check in step 2 before retrying.                              |
| `configuration`                           | Check the service connection and selected histories before retrying setup.          |
| `model` or `search-not-ready` on a search | Search by words instead: add `--intent exact-mention`.                              |
| `index-busy`                              | Another Ragabond process is indexing. Wait, then retry.                             |
| Anything else                             | Show the person the message and https://ragabond.ai/troubleshooting/. Do not guess. |

Preserve pending delivery state and service volumes while diagnosing failures.
Use the configured setup and administration commands for changes.

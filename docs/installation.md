# Install Ragabond

- **Installing for the first time?** [Follow the Quick start](../README.md#quick-start)
  to install Ragabond, set it up in your browser, and find your first chat.
- **Installed Ragabond and still need to set it up?** Run `mash init`: it
  [starts the Ragabond service](#start-the-ragabond-service), then asks which chats
  to search.
- **Already using Ragabond?** [Upgrade Ragabond](upgrades.md#upgrade-an-existing-installation).

[See what setup changes](#what-setup-changes) or
[choose another way to install](#get-ragabond-for-your-system).

<span id="start-the-local-search-service"></span>

## Start the Ragabond service

Run setup. On a computer with no Ragabond service it starts one before it does
anything else.

```sh
mash init
```

What the service needs depends on the computer:

- **Linux (x86-64 or arm64) and Apple-silicon macOS:** nothing installed
  beforehand. The service runs without containers, as ordinary programs of
  your user, and the first start downloads Ragabond's own PostgreSQL and Qdrant,
  about 140 MB on Linux and 120 MB on macOS (about 370 MB and 340 MB on
  disk).
- **Windows:** for the default setup, install
  [Docker](https://docs.docker.com/get-started/get-docker/) or Podman with
  Compose first. The service runs in containers there, and the first start
  downloads about 0.6 GB of images. Both Docker Desktop and Podman
  run on WSL 2. If WSL 2 is not set up yet, turn it on once with
  `wsl --install` in an administrator PowerShell and restart when Windows
  asks. You can also try the experimental
  [WSL 2 setup without containers](local-search.md#windows-with-wsl-2).

On macOS, Ragabond supports Apple silicon only. No release is built for Intel
Macs. On Intel, `mash init` and `mash services start` refuse every runtime.

The service without containers has been run end to end on Linux x86-64 and
on an Apple-silicon Mac, and not yet on Linux arm64. The container service
has been run on Linux and macOS and has not yet been run on Windows.

```text
Starting the Ragabond service 0.5.0 on this computer, without containers. The first start downloads PostgreSQL and Qdrant, about 140 MB on Linux and 120 MB on macOS; they take about 370 MB on Linux and 340 MB on macOS on disk.
[1/5] This computer can run the service (0:00)
[2/5] Downloading PostgreSQL 19.0 and Qdrant 1.20.0: 64 of 139 MB
```

The first start downloads what the service runs, generates its credentials
and waits until the Ragabond server answers. It shows which step it is on and the
time so far, and ends with how long the start took. Only this computer can
reach the service, and setup connects to it without asking for an address or
a token, then goes on to [your histories](#set-up-in-a-terminal). Where the
service needs Docker or Podman and neither answers, `mash init` stops before
changing anything and says how to install one. The installer's `--dashboard`
and `--setup` options start the service for you too.
[Run the Ragabond service](local-search.md)

Insights is built into the Ragabond service. [Open Insights](insights.md) in the dashboard after setup.

To set up in your browser instead, start the service by itself with
`mash services start`, then [open the dashboard](#set-up-in-your-browser):
the dashboard never starts or downloads the service. `mash services start`
also starts a stopped service and upgrades it after you upgrade Ragabond, and its
`--runtime` option chooses containers on a computer that would run without
them. [A service keeps its runtime](local-search.md#a-service-keeps-its-runtime)

To use a service that runs on another computer or a private server instead,
[connect this computer to it](local-search.md#use-a-service-on-another-computer):
setup then starts nothing here.

## Connect your histories

Use the browser dashboard or terminal wizard to choose which chats Ragabond reads.
You can [skip agent connections](#skip-agent-connections) and search on your own.

### Set up in your browser

If you installed a release or [built with the dashboard](install-methods.md#include-the-web-dashboard),
run this in a terminal:

```sh
mash dash
```

Open the address Ragabond prints and leave the terminal open. Review which chats
Ragabond will read. To search on your own, [skip agent connections](#skip-agent-connections)
before choosing **Set up and index**. When search is ready,
[find your first chat](#try-your-first-search).
[See the dashboard setup steps](dashboard.md#set-up-ragabond-from-the-dashboard).

![Setup lists the histories Ragabond will read, how far back it goes, and which agents it connects to](../assets/screenshots/setup.webp)

### Set up in a terminal

Run the terminal wizard in an interactive terminal. It is the one command a
new computer needs: on a computer with no Ragabond service it offers to start one
here, then asks about your histories. Use it also to choose a history folder
or to connect to a service running elsewhere.

```sh
mash init
```

Review the histories and choose whether to connect agents. Choose
**Set up and index** to apply your choices, or
[index without connecting agents](#skip-agent-connections). To change the
options, choose **Customize setup**. Review the configured service connection.
Press Esc or Ctrl-C
to cancel before applying changes. Once setup is done,
[try a terminal search](search.md#your-first-search).
[See more terminal options](#setup-options).

### Skip agent connections

- **In the browser**, check that **connect Ragabond to** says **no agents** before
  you choose **Set up and index**. If agents are selected, open
  **Choose agents to connect** and turn them off. On older versions, use
  **Next** to reach the agent choices and turn off each selection there.
- **In the terminal**, choose **Set up and index without connecting agents**
  if offered. If asked **Which agents should get access to Ragabond search?**,
  press Space to clear each selection, then press Enter. Decline memory
  backfill if asked. If the review lists no agents, choose **Set up and index**.
  You can also start the wizard with `mash init --no-agents`.

Skipping connections leaves existing connections and plugins in place. You can
[remove an existing connection](agents.md#disconnect-an-agent) or
[connect an agent later](agents.md#connect-claude-code-codex-or-copilot).

## Try your first search

Once setup says search is ready, open **chats**. Search for a word you
remember, such as an error or function name, and open a result to read the
original message. If the dashboard is closed, run `mash dash` and open the
address it prints.

You can also [search from the terminal](search.md#your-first-search). If you
connected an agent, start a new session and [ask it to find a chat](agents.md#try-it).
If a chat doesn’t appear, [find a missing chat](find-missing-chat.md).

Word search needs no models. To add search by meaning, follow the
[optional model setup](indexing.md#enable-semantic-search).

## What setup changes

The binary installer checks the release checksum and installs `mash` and
`mash-server`. Starting the service puts its PostgreSQL history, Qdrant
search data and service state under `~/.mash/service/native/data` when it
runs without containers, and in separate Docker or Podman volumes when it
runs in containers.
[See where history is stored](local-search.md#where-history-is-stored).

You choose what to index before Ragabond saves its settings. Ragabond uploads that
history to the configured service and leaves the agent’s original chats
untouched. Connecting an agent changes its settings so it can ask Ragabond for
excerpts. [See how Ragabond handles your history](privacy.md) or
[try Ragabond with one recent history](privacy.md#try-a-small-local-setup).

If you stop after installing, `mash uninstall` shows what’s been installed
and how to remove it. [Preview removal](uninstall.md).

<span id="install-the-cli"></span>

## Get Ragabond for your system

To install just the programs, use the scripts below, [verify and unpack a
release archive](downloads.md), or choose a package manager or source build.
Then run `mash init`, which [starts the Ragabond service](#start-the-ragabond-service)
and sets Ragabond up.

<span id="recommended-release-installers"></span>

### Install only the Ragabond binaries

Prebuilt releases cover Linux x86-64 and ARM64, macOS Apple silicon, and
Windows x64 and ARM64. The Linux binaries need glibc 2.34 or newer, available in
Ubuntu 22.04, Debian 12, RHEL 9 and later. Alpine and other musl systems,
and Intel Macs, aren’t supported: on an Intel Mac the install script and
Homebrew stop and say that Apple silicon is required.

#### macOS or Linux

```sh
curl -fsSL https://raw.githubusercontent.com/ragabondhq/ragabond/main/install.sh | sh
```

WSL uses this command too.

#### Windows

```powershell
irm https://raw.githubusercontent.com/ragabondhq/ragabond/main/install.ps1 | iex
```

Both scripts check the release checksum, install to `.local/bin` in your home
directory, and print commands with the installed path. They leave your shell
profile unchanged. Set `MASH_VERSION` to a published tag to pin a release
or `MASH_INSTALL_DIR` to choose another directory.

### Package manager alternatives

[Install with Homebrew, apt, Scoop, or mise](install-methods.md#install-with-a-package-manager).

### Build from source

[Include the browser dashboard](install-methods.md#include-the-web-dashboard)
or [build just the terminal and agent tools](install-methods.md#cli-and-agent-tools).

## Setup options

Run `mash init` in an interactive terminal to review setup choices. The
default uses the service on this computer and starts it when you confirm
indexing.

On a fresh setup, the terminal wizard reviews the history folders it found,
the history range (files or sessions updated in the last 90 days), and the
agents it can connect. Ragabond can read saved chats even if the agent’s command
is missing. **Customize setup** lets you choose a range, pick history folders
or agents, enter an existing server's settings manually, or save settings
without indexing. To connect with dashboard approval, see
[Connect another computer](shared-index.md#join-and-review-each-computer).
The wizard can also offer an optional
[memory backfill](records.md#backfill-earlier-memory) after indexing. Backfill
uses your signed-in Claude Code or Codex and sends selected chat text to its
model service.

Before indexing, the wizard checks the configured service and authentication.
If the check fails, choose
**Save configuration only**, fix the connection, then run `mash index`.
That option saves settings and skips agent connections and indexing.

The history plugin’s hooks need Python 3.9+.
[Use Ragabond with your agent](agents.md).

### Without the wizard

`mash init --yes` accepts the detected defaults: sources modified within the
last 90 days, including current sessions of all detected supported agents
(Copilot too), and available agent integrations, without historical memory
backfill. Runs without terminal input or terminal stderr are non-interactive
too. The JSON result lists the selected provider folders.

Without the wizard, `mash init` checks the service before changing anything.
When the configuration names no service, or names the one set up on this
computer, and none runs here, it [starts one here](#start-the-ragabond-service)
first, and the JSON result's `service` says whether it was `installed`,
`upgraded`, `started` or `already_running`. A service the configuration names
elsewhere is used as it is: if it does not answer, `mash init` exits with connection guidance and leaves
configuration and agent settings untouched.

| Flag | Effect |
| --- | --- |
| `--no-index` | Save configuration without indexing. It needs no service and starts none. To choose folders yourself, edit the [configuration](configuration.md), connect to the service, then run `mash index`. |
| `--no-services` | Never start the Ragabond service on this computer. For scripts that must not start or download a service: with no service configured or running, `mash init` then fails without changing anything. |
| `--no-agents` | Skip new agent connections. Existing connections remain. |
| `--force` | Non-interactive setup keeps existing configuration unless this is passed. With `--yes`, regenerates configuration from detected histories. In the wizard, opens the settings review directly. |

Without `--force`, the wizard offers to keep existing settings or review them.
Reviewing preserves settings outside the wizard and backs up the previous file.

Indexing retains unfinished uploads so a later `mash index` can resume after
a connection failure. Search and reading stored chats require the service.

### Read the result

The terminal wizard ends with a short report and a next step. Once search is
ready, look for the command to start the dashboard or a terminal search,
depending on your build. For the full JSON report, run `mash init --yes` or
redirect the wizard's stdout with `mash init > setup.json`. Prompts and progress
go to stderr.

- `"agents": []` means no agents were connected, even if indexing succeeded.
  Read `next` for the reason and follow [agent setup](agents.md). CLI search
  works without an agent.
- Each connected agent lists the settings `files` its CLI edited and the `undo`
  commands that remove the connection.
- `index_error` means the first index failed after setup was applied (for
  example, the service became unreachable). The command exits
  with that error, but the configuration, agent registrations and history
  already saved are kept and still listed. Fix the cause, then run `mash index`.
- `written: false` on a rerun means the existing configuration was reused, not
  that setup failed.
- The searchable message count covers user and assistant dialogue only. Tool
  output and reasoning can be read in a chat but are excluded from search, so
  the count can be much smaller.

## Check the release download

[Choose a release archive and check its checksum](downloads.md), or
[inspect the installer before running it](downloads.md#inspect-the-installer).

## Uninstall

Preview what Ragabond would remove with `mash uninstall`. [See what stays on your computer and how to uninstall](uninstall.md).

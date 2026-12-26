<p align="center">
  <img src="assets/mash-logo.svg" alt="Ragabond logo" width="320">
</p>

<p align="center">
  <a href="https://github.com/ragabondhq/ragabond/actions/workflows/ci.yml"><img src="https://github.com/ragabondhq/ragabond/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/ragabondhq/ragabond/actions/workflows/windows.yml"><img src="https://github.com/ragabondhq/ragabond/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows"></a>
  <a href="https://github.com/ragabondhq/ragabond/actions/workflows/desktop.yml"><img src="https://github.com/ragabondhq/ragabond/actions/workflows/desktop.yml/badge.svg?branch=main" alt="Desktop"></a>
  <a href="https://ragabond.ai"><img src="https://github.com/ragabondhq/ragabond/actions/workflows/docs.yml/badge.svg?branch=main" alt="Documentation"></a>
  <a href="https://github.com/ragabondhq/ragabond/releases/latest"><img src="https://img.shields.io/github/v/release/ragabondhq/ragabond" alt="Latest release"></a>
  <a href="#licence"><img src="https://img.shields.io/badge/License-MITNC--1.1-red.svg" alt="MITNC-1.1 licence"></a>
  <a href="https://discord.gg/jsxVgVn36"><img src="https://img.shields.io/badge/Discord-join%20the%20chat-5865F2?logo=discord&logoColor=white" alt="Discord"></a>
</p>

# Ragabond: The Multi-Agent Search History Tool

Search the chats your coding agents already saved, find the message behind a
decision, and pick up work in another agent. Ragabond is open source and self-hosted.
Run the Ragabond service on your computer or a private server you control. It keeps
your history in PostgreSQL and prepares search with Qdrant. No Ragabond account is required.
[How Ragabond handles your history](docs/privacy.md)

[Try the demo without installing](https://ragabond.ai/demo/#/search?q=checkout) · [Quick start](#quick-start) · [Docs](https://ragabond.ai/guides/)

[![Supported agents: Claude Code, Codex, GitHub Copilot, Cursor, OpenCode, Antigravity](assets/supported-agents.svg)](docs/supported-agents.md)

[![Ragabond dashboard showing the original sign-in decision in a Claude Code conversation](assets/screenshots/dashboard.webp)](https://ragabond.ai/demo/#/chat/sign-in-tokens?node=laptop&message=sign-in-tokens-2)

With the Ragabond plugin connected, ask your agent to use your past work.

- “Pick up where Claude stopped.”
- “Check this plan against our earlier requirements.”
- “Have we seen this error before? What fixed it?”

[Explore Ragabond's workflow skills](docs/plugin.md#workflow-skills)

<span id="why-mash"></span>

## Highlights

- **Pick up work in another agent.** Ask an agent connected over MCP to find
  the decision you made, cite the original message, and tell you what’s still open.
  [Follow a Claude Code to Codex handoff](docs/pick-up-work.md#follow-a-sample-handoff)
- **Multi-agent search.** Search by word or exact phrase across chats that
  Claude Code, Codex, GitHub Copilot, Cursor, OpenCode, Antigravity, and Grok Build
  already saved. [Supported histories](docs/supported-agents.md)
- **Multi-machine search.** Find a chat from your workstation on your laptop
  through the same Ragabond service, even while the workstation is asleep.
  [Search across your machines](docs/search-across-machines.md)
- **Jump straight to the original message.** Read the surrounding conversation
  and tool output in the dashboard.
  [Open the checkout outage chat](https://ragabond.ai/demo/#/chat/checkout-outage-review?node=build-box&message=checkout-outage-review-1&shared=true)
- **Save decisions with a source.** Ask a connected agent to remember a
  decision, then follow its supporting quote back to the chat.
  [Open the saved sign-in decision](https://ragabond.ai/demo/#/record/record-sign-in-tokens?node=laptop)
- **Export a whole conversation.** Save it from the dashboard as Markdown,
  HTML, or PDF. [Export a transcript](docs/dashboard.md#save-a-transcript)
- **Search from Raycast.** Find a past chat from Raycast as you type, read
  it there, or open it in its agent. [Ragabond for Raycast](#ragabond-for-raycast)
- <img src="dashboard/public/mashy.png" alt="" width="20"> **Bondito, an optional assistant.**
  Bring your own model service and API key to ask questions about your history
  and get links to chats and saved decisions.
  [Set up Bondito](docs/bondito.md#set-up-bondito) for the dashboard or an MCP client.
- **GPU acceleration for semantic search.** Optional embeddings use Windows ML
  or DirectML on supported Windows GPUs, Core ML on Apple silicon, or the CPU
  when local acceleration is unavailable. Indexing can also use a configured
  remote worker.
  [Embedding inference](docs/configuration.md#embedding-inference)

<details>
<summary>See Bondito answer a question</summary>

![Asked what caused the checkout outage last week, Bondito traces it to a database migration and quotes the Claude Code chat it came from](assets/mashy-answer.webp)

</details>

## Quick start

Already using Ragabond? [Upgrade your installation](docs/upgrades.md#upgrade-an-existing-installation).

By the end you'll have your selected agent histories from this machine
in one searchable place, and an agent that remembers your decisions.

### Start the Ragabond service

Ragabond keeps your history in a service that runs on your own computer. Setup
starts it for you: the install command below does, and so does the one
command you run after installing with a package manager:

```bash
mash init
```

On Linux and Apple-silicon macOS the service needs nothing installed
beforehand: it runs as ordinary programs of your user, and the first start
downloads Ragabond's own PostgreSQL and Qdrant, about 140 MB on Linux and 120 MB
on macOS. On Windows it runs in containers, so install
[Docker](https://docs.docker.com/get-started/get-docker/) or Podman with
Compose first (both need
[WSL 2](docs/installation.md#start-the-ragabond-service)); the first start there
downloads about 0.6 GB of images. On macOS Ragabond requires Apple silicon:
Intel Macs aren't supported.

Either way the service is reachable from this computer only. Setup shows each
step and the time so far, then connects to the service, sets up your
histories and indexes them.
`mash services start` starts the service by itself, after a restart or an
upgrade, and `mash services stop` stops it and keeps your history. Coming from
an earlier release? [Upgrade from Mash 0.4](docs/upgrades.md#upgrade-from-mash-04) ·
[Upgrade from Mash 0.3](docs/upgrades.md#upgrade-from-mash-03).
[What starting the service does](docs/local-search.md)

To keep the service on a private server instead, follow the
[Compose setup](deployment/compose/README.md), then
[connect this computer](docs/local-search.md#use-a-service-on-another-computer).

### Download the app

[Download the app for macOS, Windows or Linux](docs/downloads.md#desktop-app)
and open it to choose which histories to send to your configured service.
For terminal use, install the Ragabond programs with a command below.

### Install it yourself

Run the command for your system. It downloads Ragabond and opens setup in your
browser. You’ll need at least one saved chat from a [supported agent](docs/supported-agents.md).
See [what setup changes](docs/installation.md#what-setup-changes) and
[how to verify the download](docs/downloads.md#verify-the-checksum).

**macOS (Apple silicon) or Linux (x86-64 or ARM64)**

```bash
curl -fsSL https://raw.githubusercontent.com/ragabondhq/ragabond/main/install.sh | sh -s -- --dashboard
```

**Windows x64 or ARM64 (PowerShell)**

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/ragabondhq/ragabond/main/install.ps1))) -Dashboard
```

Open the link the installer shows you and leave the terminal open.

Prefer a package manager? Ragabond is also on
[Homebrew](docs/install-methods.md#homebrew-macos-or-linux),
[apt](docs/install-methods.md#apt-debian-or-ubuntu),
[Scoop](docs/install-methods.md#scoop-windows), and
[mise](docs/install-methods.md#mise). A package installs
Ragabond without starting setup, so run `mash init` afterwards:
[it starts the service and finishes setup](docs/installation.md#start-the-ragabond-service).

### Choose what Ragabond reads

Setup lists the agent histories it found on this machine. Pick the agents,
how far back to go, and which agents should be able to search Ragabond. Then
choose **Set up and index**. Your original chats are only read, never changed.

![Setup lists the histories Ragabond will read, how far back it goes, and which agents it connects to](assets/screenshots/setup.webp)

You can skip connecting agents or clear any preselected agents.
[See every setup step](docs/dashboard.md#set-up-ragabond-from-the-dashboard)

<span id="try-it"></span>

### Find your first chat

When setup says search is ready, type a word you remember into the search
box at the top: an error message, a function name, a ticket number. Ragabond
searches every agent at once and highlights where each chat matches.

![Searching for “checkout” finds a saved memory, a Codex chat and a Claude Code chat, with the matching words highlighted and the selected chat previewed beside them](assets/screenshots/search.webp)

Use the filters to narrow the results to one agent, machine, project or time.
[Ways to search](docs/search.md#your-first-search) ·
[Find a missing chat](docs/find-missing-chat.md)

### Read it in context

Open a result and Ragabond takes you to the exact message, with the conversation
around it. The left column lists your own prompts in that chat, so you can
jump between them, and the other sessions from the same project.

![A chat opened at its matching message, with your prompts and the project’s other sessions beside it](assets/screenshots/chat.webp)

Choose **Find in chat** to search inside a long conversation, or
**Export** to save it as Markdown. [Find and read a chat](docs/dashboard.md#find-and-read-a-chat)

### Let your agent remember

Connect an agent during setup and it can save what you decide, quoting the
message where you said it. Just ask:

> Remember that this project keeps its refresh tokens in the device keychain.

Open **memory** to see every decision and preference your agents saved.

![The memory page lists saved decisions and preferences with their project, machine and agent, with the selected decision and its evidence beside them](assets/screenshots/memory.webp)

Each one keeps its evidence. Choose **open the message** to read the exact
words it came from. A later session can ask Ragabond what was decided and why.

![A saved decision with the reason, the quoted message it came from, and its revision history](assets/screenshots/record.webp)

[Use Ragabond memory](docs/records.md) · [Connect an agent](docs/agents.md#connect-claude-code-codex-or-copilot)

### See it all at a glance

The overview is where the dashboard opens. It shows your latest chats, the
newest memories, and how many chats each machine and agent has.

![The overview: the chat to pick up where you left off, counts of chats, memories, machines and agents, then recent chats beside the memories waiting for confirmation](assets/screenshots/overview.webp)

To reopen the dashboard later, run `mash dash` and open the address it prints.
If your terminal can’t find `mash`, use the full path shown during setup or
[add Ragabond to your PATH](docs/troubleshooting.md#mash-command-not-found).

### Keep going

- **Search every machine.** Share chats from your laptop and workstation
  through your Ragabond service. [Connect another machine](docs/shared-index.md)
- **Ask Bondito.** Ask questions about your history in plain language and
  follow the answer back to its sources. [Ask Bondito](docs/bondito.md)
- **Search from the terminal.** `mash search 'refresh token'` works anywhere.
  [Search from the terminal](docs/search.md#your-first-search)
- **Export chats.** Save many chats at once as Markdown, JSON or a Ragabond
  archive. [Export many chats](docs/dashboard.md#export-many-chats-at-once)
- **Open it on your phone.** Reach the dashboard from another device.
  [Open the dashboard elsewhere](docs/dashboard-access.md)

### Ask your agent

Prefer to let your agent do the setup? Paste this into Claude Code, Codex, or
another coding agent.

> Read https://ragabond.ai/setup.md and set up Ragabond on this machine.
> Review the choices with me first.

If you already have the [Ragabond plugin](docs/plugin.md#start-with-the-plugin),
ask your agent to use its `setup` skill. If you installed Ragabond yourself, you
can [connect an agent later](docs/agents.md#connect-claude-code-codex-or-copilot).

<span id="build-from-source"></span>

For package managers, source builds, or terminal setup, see the
[installation guide](docs/installation.md). To try Ragabond with less history,
follow the [local trial guide](docs/privacy.md#try-a-small-local-setup).

<!-- quick-start-end -->

## Ragabond for Raycast

On a Mac, the Raycast extension searches your chats as you type, shows the
passage that matched, and opens a chat in Ragabond, Claude or Codex. A second
command lists the decisions and notes Ragabond remembers.

![Ragabond in Raycast: a search for “customers” lists matching chats under Today and This week, each with its agent’s tile, project and age](raycast/metadata/mash-1.png)

[Install it from the Raycast Store](https://www.raycast.com/james_ko/mash), or read
[what it does](raycast/README.md).

## Privacy

With the default local setup, indexing and search stay on your machine.
Sharing history across your machines is optional.

Ragabond masks recognizable credentials in results by default, but detection is
best effort. Local history and exports can contain sensitive text;
treat backups like the original chats. Ragabond never modifies the contents of
the agent’s source history. When an agent searches through Ragabond, the results
it receives become part of that agent's context. [Privacy and redaction →](docs/privacy.md)

## Tested with

See [how each agent's history has been tested on Linux, macOS, and Windows](docs/supported-agents.md#tested-with).
[Linux CI](https://github.com/ragabondhq/ragabond/actions/workflows/ci.yml) · [Windows CI](https://github.com/ragabondhq/ragabond/actions/workflows/windows.yml) · [Docs checks](https://github.com/ragabondhq/ragabond/actions/workflows/docs.yml)

## Documentation and contributions

[Browse the guides](docs/README.md), [get help with a problem](docs/troubleshooting.md),
or [report a security concern privately](SECURITY.md#report-a-vulnerability).
[Architecture overview](docs/architecture.md) ·
[Download and verify a release archive](docs/downloads.md).
To fix a guide or send a code change, see [Contributing](CONTRIBUTING.md#where-to-start).

## Licence

Ragabond is licensed under the [MITNC-1.1 licence](LICENSE).

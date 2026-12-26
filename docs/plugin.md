# The Ragabond plugin for Claude Code, Codex, Copilot, OpenCode, Antigravity and Cursor

The Ragabond plugin lets Claude Code, Codex, GitHub Copilot CLI, OpenCode,
Antigravity, or Cursor look up previous work as you chat, save a decision when you ask, and open the Ragabond dashboard.
It adds skills and hooks. Ragabond’s [MCP server](mcp.md) gives the agent the
search tools those skills use. You can also use MCP on its own and ask the agent
to search with Ragabond.

- **Already using the Ragabond dashboard or terminal?** [Connect your agent](agents.md#connect-claude-code-codex-or-copilot)
  without indexing again. Setup installs the plugin for agents it connects.
- **Already installed the plugin from your agent’s marketplace?** [Finish setup in the agent](#finish-setup-in-the-agent).
- **Starting from scratch?** Follow the [quick start](../README.md#quick-start),
  or [install the plugin first](#start-with-the-plugin) and let your agent walk
  you through setup.

<span id="install-update-and-remove"></span>

## Install the plugin

<span id="requirements"></span>

Installation needs internet access. The hooks need Python 3.9 or later
(`python3`, `python`, or the Windows `py` launcher).

### Start with the plugin

Run the two terminal commands for your agent. If you already added the Ragabond
marketplace, use the second command.

#### Claude Code

```sh
claude plugin marketplace add ragabondhq/ragabond
claude plugin install mash@mash
```

#### Codex

```sh
codex plugin marketplace add ragabondhq/ragabond
codex plugin add mash@mash
```

#### Install in GitHub Copilot CLI

```sh
copilot plugin marketplace add ragabondhq/ragabond
copilot plugin install mash@mash
```

### Finish setup in the agent

Start a new session. In Claude Code, run `/mash:setup`. In Codex or Copilot,
say “Use the Ragabond setup skill to set up Ragabond on this computer.” The agent
reviews what will be installed and which chats to index with you, then shows
you how to open the dashboard. Agent connections are optional. If you choose
to connect Copilot CLI with Ragabond v0.1.1-alpha or earlier, [complete the Copilot connection](#github-copilot-cli)
after setup.

If you connected an agent, restart it and ask “Use Ragabond to find an earlier chat
about authentication. Show me the message behind the answer.” Use a topic you
have discussed before. To turn on the Codex hooks, open `/hooks` in Codex and review
and trust Ragabond’s hooks. [Check a connection](agents.md#confirm-the-connection)
if the agent cannot find Ragabond.

## Skills and commands

Ask “Pick up where Claude stopped” or “Check this plan against our earlier
requirements.” One plugin provides nine workflow skills for questions like
these and nine core skills for searching history and managing Ragabond.

In Claude Code, use `/mash:resume`, `/mash:check your plan`, or the other names
below after `/mash:`. In Codex and GitHub Copilot CLI, select the skill or ask
in plain words. In [OpenCode](#opencode), [Antigravity](#antigravity) and
[Cursor](#cursor), select the name with a `mash-` prefix, such as `mash-resume`,
`mash-save-memory`, or `mash-history`.

### Workflow skills

| Ask | Skill | What you get |
| --- | --- | --- |
| “Pick up where Claude stopped.” | `resume` | The latest objective, completed and unfinished work, blockers, and the next action, checked against current project state when available. |
| “Get the next agent ready to take over.” | `handoff` | A continuation brief in the conversation covering scope, decisions, working state, validation, failed attempts, and next steps. `resume` can find it once the chat is indexed. |
| “What did I accomplish this week?” | `standup` | A report of accomplishments, ongoing work, and blockers across agents and machines, grouped by project. With no period specified, it covers the previous working day. |
| “What should you know before working on this?” | `brief` | A task-specific briefing with relevant requirements, decisions and rationale, preferences, related work, and open questions. |
| “Does this plan respect what we agreed?” | `check` | Conflicts and omissions in a supplied plan or change, compared with earlier requirements and later corrections, with supporting messages. |
| “Have we seen this error before?” | `troubleshoot` | Previous incidents, attempted fixes and their outcomes, with an assessment of what applies to the current problem. |
| “What did our experiments actually show?” | `results` | A comparison of recorded results that preserves methods, versions, conditions, uncertainty, and references to supporting artifacts. |
| “Chart my conversations by agent this month.” | `analyze` | Reproducible analytical queries, charts, source coverage and supporting messages through optional [Ragabond Insights](insights.md). |

Workflows cite the history behind their answers and account for later
corrections. They identify gaps in the available evidence. A reported test
result keeps its date and conditions, and current-state claims require a
fresh check where available. [Follow a sample handoff](pick-up-work.md#follow-a-sample-handoff)

### Core skills

| Ask | Skill | What you get |
| --- | --- | --- |
| “Set up Ragabond on this machine.” | `setup` | Guided installation, agent connections, and a check that you can find an earlier conversation. |
| “Is Ragabond working? Why is yesterday's chat missing?” | `status` | Indexing, search, connection and synchronization readiness, with suggested repairs. |
| “Open the Ragabond dashboard.” | `dashboard` | The [dashboard](dashboard.md) in your browser, optionally at a particular chat or memory. |
| “Find that conversation about deployment.” | `history` | Relevant conversations and messages, with sources. The agent also uses this when you refer to earlier work. |
| “Remember that we deploy from main only.” | `save-memory` | A saved decision, preference or factual note with supporting evidence. “Note that…” works too. |
| “Show saved memories about deployment.” | `show-memory` | Saved decisions, preferences and notes for a topic or project, with their sources and any need for review. |
| “Let's review Ragabond's saved memories.” | `review-memory` | A guided review of unconfirmed, stale or conflicting records. You choose which to keep, correct, withdraw, remove or skip. |
| “Forget that memory.” | `forget` | One saved record or indexed chat identified for correction or removal, with confirmation before deletion. |
| “Save this conversation as a file.” | `export` | The chat's [Export menu](dashboard.md#save-a-transcript) for Markdown, HTML or PDF, or a Markdown file written by the agent when requested. |

`history` searches conversations. `show-memory` retrieves records saved or
captured as [memory](records.md). After saving, the agent confirms the
statement it saved. It refuses to save credentials and tokens. Removal is
permanent, so `forget` shows the target and asks for confirmation first.

## What happens without asking

| When | What the plugin does | Turn it off |
| --- | --- | --- |
| A session starts | Shows the agent [an index of this project's saved records](records.md#recall-records) (one line each, at most 50 lines and 4,096 bytes), from every machine sharing your Ragabond service, and recent chats, and starts a background `mash index` at most once every ten minutes | `MASH_AUTO_INDEX=off` stops the indexing. `MASH_RECORD_RECALL=off` stops the saved records in session and file hints. Chat hints still appear. |
| You send a message that looks back at earlier work, or names something the conversation has not mentioned | Reminds the agent to search Ragabond before guessing | `MASH_PROMPT_RECALL=off` |
| You state a lasting decision or preference | Reminds the agent how to save it. A session that runs long without saving anything gets one reminder at most every fifteen minutes | `MASH_RECORD_CAPTURE=off` |
| The agent reads a file in the project | Shows records and earlier chats about that file, once per file and session | `MASH_FILE_RECALL=off` |

In Copilot CLI, OpenCode and [Antigravity](#antigravity) the note about a file
arrives with what the agent read, just after the read, not before it.
[Cursor](#cursor) gets no reminders with your messages.

Set a switch in the environment the agent starts in. Every hook does nothing,
silently, when Ragabond is missing, not set up, or slow to answer, so it never
blocks the agent. The hooks call Ragabond on your machine. Excerpts they show at
session start or on file reads enter the agent’s context, which it can send to
its model provider. Enabled hooks can run without an MCP connection. For
dashboard or terminal use only, [remove any installed Ragabond plugin](#update-or-remove-the-plugin)
and [disconnect the agent](agents.md#disconnect-an-agent).
[When history can leave your machine](privacy.md#when-history-can-leave-your-machine)

## Update or remove the plugin

The plugin and the `mash` program are released together. A marketplace can
offer a newer plugin before the matching binary is published. Run
`mash status --installation` to see which component needs an update. A
newer plugin can work with the current binary when its tool contract and
other installation checks match. Start a new session after an update.
To remove the plugin, run the command for your agent.

```sh
claude plugin uninstall mash@mash
codex plugin remove mash@mash
copilot plugin uninstall mash@mash
```

For OpenCode, rerun `mash init` to update the plugin, and
[remove it with OpenCode's own command](#opencode). For Antigravity, rerun `mash init` to update
it, and remove it with `agy plugin uninstall mash`. For Cursor, rerun
`mash init` to update it, and remove it by deleting
[its folder](#cursor).
To remove the search tools too, [disconnect the agent](agents.md#disconnect-an-agent).

## GitHub Copilot CLI

Mash 0.2.0 and later connect GitHub Copilot CLI from `mash init` when
`copilot` is on your `PATH`. In v0.1.1-alpha and earlier, Ragabond can read
Copilot’s saved chats, and you can manually give Copilot access to Ragabond search.
After [setting up Ragabond](../README.md#quick-start), register its tools from a
terminal.

```sh
copilot mcp add mash -- mash mcp
```

If Copilot cannot find `mash`, replace the executable after `--` with the
quoted full path to your installation. Optionally [install the Copilot plugin](#install-in-github-copilot-cli)
for skills and hooks. Open a new Copilot session and ask it to use Ragabond to
find an earlier chat. `copilot mcp list` shows `mash`, and `copilot plugin list`
shows `mash@mash` if you installed the plugin.

In v0.1.1-alpha and earlier, remove the Copilot connection before uninstalling Ragabond.
If you installed the plugin, run its removal command too.

```sh
copilot plugin uninstall mash@mash
copilot mcp remove mash
```

- Copilot keeps these in `~/.copilot` (or the directory `COPILOT_HOME`
  names): the tools in `mcp-config.json`, the installed plugin in
  `config.json` and `installed-plugins`.
- `mash init --backfill-memory` does not accept Copilot. Reviewing old chats
  that way would spend your premium requests, so only Claude Code and Codex
  are offered for it.
- Saving to [memory](records.md) from a Copilot session needs a `mash` that
  can read Copilot's running session. `mash --version-info` lists `copilot`
  under `session_citations` when it can; with an older `mash` the plugin
  recalls but does not ask Copilot to save.
- On Windows the Copilot hooks run through PowerShell and call `python`.
  The hooks have no recorded Windows verification yet.

## OpenCode

Mash 0.3.3 and later connect OpenCode 2 or later from `mash init` when
`opencode` is on your `PATH`. OpenCode installs plugins as packages, so the
plugin comes in two parts:

- `mash init` writes `~/.mash/plugin/opencode`, which holds the skills and
  the recall scripts, so they match your `mash`. Rerun `mash init` after
  upgrading Ragabond to refresh it; `mash status --installation` says when it is
  out of date.
- It has OpenCode install a small package that runs them, with
  `opencode plugin add 'github:ragabondhq/ragabond#main::path:plugins/mash/opencode'`.
  This step needs network access and Git. OpenCode keeps that package up to
  date itself. `mash init --marketplace OWNER/REPO` installs it from a fork.
- It registers the search tools with `opencode mcp add --global mash`. Both
  commands edit OpenCode's own config, `~/.config/opencode/opencode.json` or
  `opencode.jsonc`.

What to expect:

- Skills have a `mash-` prefix, because OpenCode lists skills by bare name:
  `mash-save-memory`, `mash-show-memory`, `mash-status`, and `mash-history`.
  Pick one or ask in plain words.
- Session, prompt and file-read recall work as in the table above. Your
  message is saved as you wrote it; recall is given to the agent beside it.
  The hooks need Python 3.9 or later and are untested on Windows.
- The plugin recalls but does not ask OpenCode to save to
  [memory](records.md) unprompted: `mash` cannot yet check a quote against a
  running OpenCode session. You can still ask it to remember something once
  the chat is indexed.
- `mash init --backfill-memory` does not accept OpenCode.
- OpenCode 1 gets the search tools only. It had another plugin API, for
  which Ragabond has no plugin: `mash init` registers the tools and says to
  upgrade OpenCode.

To disconnect, run `opencode plugin list` and pass the source it shows for
`mash` to `opencode plugin remove`. OpenCode has no command that removes a
server: delete the `"mash"` entry under `"mcp"`, `"servers"` in its config
file. [`mash uninstall`](uninstall.md) removes the folder Ragabond wrote and
names those two steps; it never edits OpenCode's file.

## Antigravity

Mash 0.3.3 and later connect Antigravity from `mash init` when its
command-line program, `agy`, is on your `PATH`. The Antigravity app and IDE
do not include `agy`: install the Antigravity CLI first, or `mash init` will
not offer Antigravity. The plugin comes with `mash` itself and needs no
network access:

- `mash init` registers the search tools with `agy mcp add mash`. It writes
  the plugin to `~/.mash/plugin/antigravity` and runs `agy plugin install` on
  that folder, which copies it to `~/.gemini/config/plugins/mash`. Antigravity
  loads the copy.
- Rerun `mash init` after upgrading Ragabond: it has `agy` install the newer
  plugin over the copy. `mash status --installation` says when the copy is
  out of date, and when you have turned it off with `agy plugin disable mash`.
- Skills have a `mash-` prefix, because Antigravity lists a plugin's skills
  by bare name: `mash-save-memory`, `mash-show-memory`, `mash-status`, and
  `mash-history`. Pick one or ask in plain words.
- Session, prompt and file-read recall work in the Antigravity CLI. They
  were checked with `agy` 1.5.19 in sessions with Gemini. The note about a
  file arrives just after the read, before the agent's next step. In the
  Antigravity app and IDE they are untested, and may add nothing there. The search tools and
  skills do not depend on them. The hooks need Python 3.9 or later.
- The plugin does not ask Antigravity to save to [memory](records.md)
  unprompted: `mash` cannot yet check a quote against a running Antigravity
  session. You can still ask it to remember something once the chat is
  indexed.
- `mash init --backfill-memory` does not accept Antigravity.

To disconnect, run Antigravity's own commands, as
[`mash uninstall`](uninstall.md) does:

```sh
agy mcp remove mash
agy plugin uninstall mash
```

## Cursor

Mash 0.3.3 and later connect Cursor from `mash init` when Cursor is on
the machine: its CLI (`cursor-agent`) or the editor's `cursor` command is on
your `PATH`, or `~/.cursor` exists. No command-line program is needed.

Cursor is the one agent whose own files Ragabond writes. Every other agent is
connected through that agent's own commands, but Cursor's CLI has no command
that adds an MCP server and none that installs a plugin. So `mash init`
writes exactly two things in `~/.cursor`, and nothing else there:

- **A `mash` entry under `mcpServers` in `~/.cursor/mcp.json`**, which runs
  the search tools. Ragabond creates the file if there is none. Every other
  server and setting in it stays exactly as written. If the file is not
  valid JSON, Ragabond does not touch it and tells you; fix the file and rerun
  `mash init`.
- **The folder `~/.cursor/plugins/local/mash`**, Cursor's place for a local
  plugin. It is a copy of `~/.mash/plugin/cursor`, which comes with `mash`
  itself and needs no network access. Ragabond replaces only that folder.

What to expect:

- Cursor may show the `mash` server as needing approval. When `cursor-agent`
  is installed, `mash init` runs `cursor-agent mcp enable mash` for you. If
  that fails, for example because you are signed out, or you have no CLI,
  run it yourself or approve `mash` in Cursor's settings. Ragabond cannot see
  what you have approved, so `mash status --installation` repeats this advice.
- Rerun `mash init` after upgrading Ragabond: it replaces the folder with the
  newer plugin. `mash status --installation` says when the copy is out of
  date.
- Skills have a `mash-` prefix: `mash-save-memory`, `mash-show-memory`,
  `mash-status`, and `mash-history`. Pick one or ask in plain
  words.
- Session and file-read recall work in Cursor's CLI (`cursor-agent`), where
  they and the skills were checked in live sessions. The same folder is
  where the Cursor editor looks for a local plugin, but the editor itself
  has not been checked. The search tools do not depend on either. The hooks
  need Python 3.9 or later.
- There are no reminders with your messages: Cursor's hook for a submitted
  prompt cannot add anything to it.
- The plugin does not ask Cursor to save to [memory](records.md) unprompted:
  `mash` cannot yet check a quote against a running Cursor session. You can
  still ask it to remember something once the chat is indexed.
- `mash init --backfill-memory` does not accept Cursor.

If you also use Ragabond's Claude Code plugin, Cursor may show Ragabond's skills and
recall twice. By default Cursor imports Claude Code's plugins, skills and
hooks from `~/.claude`. To stop that, turn off **Include Third-Party Plugins,
Skills, and Other Configs** under Cursor Settings → Agents → Third-Party
Imports. That switch covers everything Cursor imports from other agents, not
only Ragabond.

To disconnect, delete the `"mash"` entry under `"mcpServers"` in
`~/.cursor/mcp.json` and the folder `~/.cursor/plugins/local/mash`.
[`mash uninstall`](uninstall.md) deletes both for you. It keeps the file,
with an empty `mcpServers` when Ragabond's was the only server.

## Check that it is working

```sh
mash status --installation
```

Each agent's `connection` is `full` when the tools and plugin are both in
place, and `mcp-only` when only the tools are connected. `next_action` gives
the next step when an integration needs attention. For Copilot in v0.1.1-alpha and
earlier, use [Copilot’s own checks](#github-copilot-cli).
[Use Ragabond with your agent](agents.md#confirm-the-connection)

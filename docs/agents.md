# Use Ragabond with your agent

Connect Claude Code, Codex, GitHub Copilot CLI, OpenCode, Antigravity, or
Cursor to let it look up earlier work when you ask. A connected agent can search any history you've indexed, and
the results it reads become part of its context. [Supported agents](supported-agents.md)
· [How Ragabond handles your history](privacy.md)

If you installed the Ragabond plugin from your agent’s marketplace, [finish setup in the agent](plugin.md#finish-setup-in-the-agent).
For a different agent with a local MCP server option, [connect it manually](mcp.md#connect-another-mcp-client).

<span id="connect-claude-code-codex-or-copilot"></span>

## Connect an agent after setup

If this is your first time, follow the [quick start](../README.md#quick-start)
and choose the agents you want to connect when asked. Once your chats are
searchable, you can add a connection without indexing them again.

### In the browser

1. In **settings**, choose **Connect an agent**. If your version calls the
   link **go through setup**, use that link instead.
2. Keep the history and date choices. Open **Choose agents to connect** and
   select the agents you want. Older versions may show the agent choices
   under **Customize setup** or after you choose **Next** on the history
   screens. Clear any agents you do not want to set up.
3. Select **Set up without indexing**. Start a new session in the agent and
   [try a search](#try-it).

Ragabond looks for the agent's CLI on the computer running the dashboard. If you
just installed the agent or added it to `PATH`, restart the dashboard from a
terminal where that command works. If the dashboard is read-only, follow the
terminal steps on that computer.

### In a terminal

Open the setup wizard with indexing disabled.

```bash
mash init --no-index
```

1. Choose **Use existing settings** to keep your history selection.
2. On **Which agents should get access to Ragabond search?**, use Space to leave
   just the agents you want selected. If asked about memory backfill, you can
   decline it.
3. Choose **Set up without indexing**, then restart the agent to load its
   connection. [Try a search](#try-it).

If the agent is missing from your choices, check whether its command works in
that terminal, for example with `codex --version`. Install its CLI or add
it to `PATH`, then rerun the command above.

Mash 0.2.0 and later include guided GitHub Copilot CLI setup. In v0.1.1-alpha
and earlier, [connect Copilot CLI manually](plugin.md#github-copilot-cli).
OpenCode and Antigravity setup arrived in 0.3.3; see what
differs for [OpenCode](plugin.md#opencode) and for
[Antigravity](plugin.md#antigravity), which is connected through its `agy`
CLI. Cursor setup arrived in 0.3.3 too, and
[works differently](plugin.md#cursor): Cursor needs no command-line program,
and is offered when Cursor is installed.

### What the connection installs

Ragabond uses each chosen agent's own CLI (`claude`, `codex`, `copilot`,
`opencode`, or Antigravity's `agy`) to install two things. Cursor is the one
exception: its CLI has no command for either, so Ragabond writes its own two
entries in `~/.cursor` itself.

- an **MCP server**: the Ragabond search tools the agent can call (MCP, the Model
  Context Protocol, is how agents run external tools);
- the **[Ragabond plugin](plugin.md)**: a `history` skill that tells the
  agent when and how to search, a `save-memory` skill that saves something to
  [memory](records.md) when you ask (`/mash:save-memory` in Claude Code), and
  hooks that [keep new chats searchable](#keep-new-chats-searchable).

Those commands edit the agent's user settings: `~/.claude.json`,
`~/.claude/settings.json` and `~/.claude/plugins` for Claude Code;
`~/.codex/config.toml` and `~/.codex/plugins` for Codex; and
`~/.copilot/mcp-config.json`, `~/.copilot/config.json` and
`~/.copilot/installed-plugins` for GitHub Copilot CLI; and
`~/.config/opencode/opencode.json` or `opencode.jsonc` for OpenCode, which
installs a small package that runs the skills and scripts Ragabond writes to
`~/.mash/plugin/opencode`; and
`~/.gemini/config` for Antigravity, where `agy` keeps a copy of the folder
Ragabond writes for it, `~/.mash/plugin/antigravity`. For Cursor, Ragabond itself
adds a `mash` entry under `mcpServers` in `~/.cursor/mcp.json`, leaving the
rest of that file as it was, and writes the folder
`~/.cursor/plugins/local/mash`, a copy of `~/.mash/plugin/cursor`; it writes
nothing else in `~/.cursor`. Ragabond also records
the connected agents in its own `config.toml`, so that
[`mash status --installation`](#confirm-the-connection) can report one that
later loses its connection.

Requirements for the plugin:

- Installing it needs network access, except for Antigravity and Cursor,
  whose plugin comes with `mash` itself.
- Its hooks need Python 3.9+ (`python3`, `python`, or the Windows `py`
  launcher).

If the plugin fails to install, the agent can still search through the MCP
server when you ask it to; it lacks only the skill and the hooks.

Running `mash init` again repairs a registration that points at a missing or
different Ragabond executable.

<span id="try-it"></span>

## Ask your agent to find past work

Ask your agent:

- “Use Ragabond to find what we decided about authentication.”
- “Why did we choose this approach, and what did we change afterward?”
- “Find the chat where we discussed this repository's deployment.”
- “What did we work on last week? Show me the messages behind the answer.”
- “Find the earlier conversation about this error.”

The agent searches, reads the messages behind the results, and answers with
the chat's title, date, or a link as its source. It gives raw session and
message IDs only if you ask for them.

For decisions, Ragabond can return the rationale saved with a record and the
messages it cites. From a cited message, it can trace later file, commit,
issue, and pull request references in that chat or follow a specific artifact
across chats in the same project. An artifact that was only mentioned appears
as a mention. See the [tool reference](tools.md#tool-decision_history).

To invoke the skill explicitly, use `/mash:history` in Claude Code. In
Codex or Copilot, select `history`. In OpenCode, Antigravity or Cursor, select
`mash-history`. You can also ask in plain words. For a briefing, a plan review,
or a previous fix, use the [workflow skills](plugin.md#workflow-skills).

<span id="confirm-the-connection"></span>

## Check whether the agent is connected

Start a new session in the agent you connected. Ask it to use Ragabond to find
a chat you can already find in the dashboard. If it cannot see Ragabond, check
what is registered on that computer.

```bash
mash status --installation
```

In the JSON report, `summary.clients` lists each agent with a `connection`:

| `connection` | Meaning |
| --- | --- |
| `full` | Nothing needs attention. |
| `mcp-only` | The Ragabond tools are connected. The plugin, skill, or hooks need attention. |
| `none` | Ragabond has no usable connection to that agent. It may have been skipped during setup. |

When something needs repair, `next_action` gives the next step. Indexing
does not fix a connection. If the marketplace plugin is newer than your
CLI, the report checks whether they declare the same tool contract.
Compatible tools and intact plugin files can stay in use. A different
contract needs a matching CLI release.

An `unconfigured` count with `next_action: null` means Ragabond found agent data
without a connection and has no repair to suggest. You can still search
indexed chats in the dashboard or terminal.

The command exits with status 1, still printing the report, when an agent
needs attention and is one that `mash init` connected, one configured for
Ragabond, or one named with `--agent`. Agents you never connected are fine to
leave unused.

To check one agent and also launch its MCP server in a fresh process:

```bash
mash status --installation --agent codex --probe
mash status --installation --agent claude-code --probe
mash status --installation --agent copilot --probe
mash status --installation --agent opencode --probe
mash status --installation --agent antigravity --probe
mash status --installation --agent cursor --probe
```

In v0.1.1-alpha and earlier, `--agent copilot` is not available.
[Check from Copilot CLI](plugin.md#github-copilot-cli) instead.

A successful probe verifies a new process, not the connection in an
already-open chat. Restart the agent after setup, repairs, or upgrades.
If the probe reports that project settings may override the connection, run
it outside the project to check the user-level registration. Check the
project's connections inside your agent.

<span id="keep-new-chats-searchable"></span>

## Refresh your chat history

The plugin's hook indexes new history in the background when an agent session
starts, at most once every ten minutes. It does not follow the current
conversation as it happens. Set `MASH_AUTO_INDEX=off` in the agent's
environment to turn it off.

To index now, run `mash index`. To index continuously, keep
`mash index --watch` running in another terminal.
See [keeping history current](synchronization.md).

<span id="disconnect-an-agent"></span>

## Remove an agent connection

Run the agent's own removal commands (`mash init` lists them as `undo`):

```bash
claude mcp remove --scope user mash
claude plugin uninstall mash@mash
codex mcp remove mash
codex plugin remove mash@mash
copilot mcp remove mash
copilot plugin uninstall mash@mash
agy mcp remove mash
agy plugin uninstall mash
```

OpenCode removes the plugin with `opencode plugin remove`, given the source
`opencode plugin list` shows for `mash`. It has no command that removes a
server: open its config file (`~/.config/opencode/opencode.json` or
`opencode.jsonc`) and delete the `"mash"` entry under `"mcp"`, `"servers"`.
Ragabond never edits that file itself.

Cursor has no removal commands either. Delete the `"mash"` entry under
`"mcpServers"` in `~/.cursor/mcp.json` and the folder
`~/.cursor/plugins/local/mash`. Because Ragabond wrote those two itself,
[`mash uninstall`](uninstall.md) deletes them for you.

To remove Ragabond from the machine as well, see
[uninstall](uninstall.md).
If you keep Ragabond, remove the agent from
[`[agents] connected`](configuration.md#connected-agents) so status stops
expecting that connection.

## Other MCP clients and manual setup

Any other client that supports stdio MCP servers can run `mash mcp`. Use the
[MCP configuration example](mcp.md#connect-another-mcp-client), including any
environment variables your configuration needs.

For common connection problems, see [troubleshooting](troubleshooting.md).

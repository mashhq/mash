# Supported agents

For an agent without a built-in history reader, use the
[Python exporter SDK and custom-agent inbox](custom-agents.md).

Search saved chats in the [browser dashboard](dashboard.md) with `mash dash`
or from the [terminal](search.md). Both work with any of the histories below.

![The agents page: chat counts, machines and latest activity for each agent](../assets/screenshots/agents.webp)

You can also [connect an agent](agents.md#connect-claude-code-codex-or-copilot)
and ask it to find past work for you. This is optional. A connected agent can
search any history you've indexed, including chats from other agents.

[Set up Mash and find your first chat](../README.md#quick-start).

| Agent | Saved chats Mash can read | Connect with `mash init` |
| --- | --- | --- |
| Claude Code | Local Claude Code conversations | Yes |
| Codex | Local Codex conversations | Yes, through the Codex CLI |
| GitHub Copilot CLI | Local command-line sessions | Yes, through the Copilot CLI, in Mash 0.2.0 and later. [Manual connection in v0.1.1-alpha and earlier](plugin.md#github-copilot-cli) |
| GitHub Copilot Chat in VS Code | Chats saved by VS Code on your computer | — |
| OpenCode | Conversations in the local OpenCode database | Yes, through the OpenCode CLI, in 0.3.3 and later. [What differs](plugin.md#opencode) |
| Cursor | Command-line chats and supported editor chat formats | Yes, by writing two entries in `~/.cursor`, in 0.3.3 and later. [What differs](plugin.md#cursor) |
| Grok Build | Session stores saved by the Grok Build agent host | Yes |
| Antigravity | Conversations saved in local app and IDE databases | Yes, through the Antigravity CLI (`agy`), in 0.3.3 and later. [What differs](plugin.md#antigravity) |

## Claude Code side questions are not indexed

Claude Code side questions — `/btw` in the terminal and the side-question
panel in the VS Code extension — never enter the conversation history.
Claude Code does not write them to the transcript store Mash reads
(`~/.claude/projects/`), so Mash cannot index them. In the terminal the
thread is kept in memory only and is gone when you exit Claude Code. The
VS Code extension keeps its own copy of the newest 20 exchanges until
they expire on the `cleanupPeriodDays` schedule, but that copy is not
part of the transcript store.

To keep a side question, ask it in the main conversation instead, or
fork it into work Mash can read: while its answer is showing in the
terminal, press `f` to start a forked subagent that inherits the
conversation plus the question and answer and continues with full tool
access (local sessions only). Subagent transcripts are saved with the
session, so Mash indexes them.

For clients that support local MCP servers over standard input and output,
see [how to connect manually](mcp.md#connect-another-mcp-client).

## If a chat is missing

Run `mash init` to review which agents Mash found and which histories it will
read. If Mash is already set up, choose **Customize setup** to change your
selection. If you keep your history in a custom location, use the
[configuration guide](configuration.md#choose-histories-and-an-age-limit) to add it.

Run `mash index` to read newly saved chats. By default, Mash starts with the last
90 days. See [how to include older chats](indexing.md#add-older-history) and
[where VS Code remote sessions are saved](indexing.md#copilot-in-vs-code-remote-windows).

## Tested with

These are the histories Mash has indexed and searched so far.

| Agent | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Claude Code | Daily use | Daily use | Light use |
| Codex | Daily use | Daily use | Light use |
| GitHub Copilot | Light use | Light use | Recorded history only |
| OpenCode | Recorded history only | Light use | Simulated in CI |
| Antigravity | Recorded history only | Light use | Recorded history only |
| Cursor | Recorded history only | Partial | Recorded history only |
| Grok Build | Light use | Recorded history only | Recorded history only |

- **Daily use** covers hundreds of real chats from an installed agent on that system.
- **Light use** covers fewer than twenty real chats from an installed agent.
- **Simulated in CI** means an automated test writes history as the agent would
  while Mash indexes it.
- **Partial** means Mash read chats from a real Cursor CLI installation.
  Some older Cursor editor formats are unsupported.
- **Recorded history only** means tests use records in the agent's format.
  Verification against an installed copy on that system is still pending.

[Linux CI](https://github.com/ragabondhq/ragabond/actions/workflows/ci.yml) and
[Windows CI](https://github.com/ragabondhq/ragabond/actions/workflows/windows.yml) run
on pushes. [Apple Silicon build and smoke checks](https://github.com/ragabondhq/ragabond/actions/workflows/macos-build.yml)
run on demand. If your chats are missing or look wrong, you can
[open an issue](https://github.com/ragabondhq/ragabond/issues) with the agent name,
version, and operating system.

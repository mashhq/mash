# Connect another MCP client

`mash init` connects Claude Code, Codex and, in 0.3.3 and later,
[OpenCode](plugin.md#opencode), [Antigravity](plugin.md#antigravity) and
[Cursor](plugin.md#cursor) for you. For GitHub Copilot CLI,
see [connection steps for your Ragabond version](plugin.md#github-copilot-cli).
Any other client that can start a local (stdio) MCP server can run `mash mcp`
itself.

## Connect another MCP client

After [setting up Ragabond](installation.md), add an entry like this to your
client's MCP configuration:

```json
{
  "mcpServers": {
    "mash": {
      "command": "/absolute/path/to/mash",
      "args": ["mcp", "--config", "/absolute/path/to/config.toml"]
    }
  }
}
```

Replace the paths with your installed executable and Ragabond configuration.
The exact configuration format depends on your client. For shared history,
also make your configured token environment variable available to the client.

For a small model, or an agent that should only read, add `"--lean"` after
`"mcp"`. Ragabond then offers eight tools that find and
read chats and memories (`search`, `list_chats`, `view`, `list_records`,
`recall_records`, `get_record`, `status` and `help`), which takes less than
half the room in the model's context. Nothing that saves memories, indexes or
maintains Ragabond is offered.

Restart the client, then ask it to use Ragabond to find an earlier conversation.
It should call Ragabond's `search` tool and answer from your history. After a Ragabond
upgrade there is nothing to restart: a running session uses the new `mash` from
its next call, and a new build that fails to start is reported by name. Agents
that do not refresh their tool list mid-session, such as Codex by default, reach
tools added by the upgrade through `mash_call`.

## Use advanced SQL

The standard MCP connection offers typed tools for history and analytics.
If you need to run custom analytical SQL through MCP, set
`MASH_MCP_ALLOW_SQL=1` in the Ragabond server entry of your MCP client's
environment and restart the connection. This adds `describe_analytics` and
`query_analytics`. In a query, write placeholders as `$name` and put their
values in `parameters`. The `--lean` connection offers its smaller tool set.

## Ask Bondito from an MCP client

Once the Ragabond service has an [assistant model configured](bondito.md#set-up-bondito),
set `MASH_MCP_ALLOW_MASHY=1` in your MCP client's environment for the Ragabond
server and restart that connection. Ask your agent to use `ask_mashy` for a
question like “Why did we choose port 8080?” Bondito runs on the Ragabond service
and returns its answer, source links, and whether it could finish. Model calls
use the service's configured provider and count toward its spending limits.

For “Did we ever reverse that decision?” send the earlier question and
answer as `messages`, alongside the new `question`. Reuse the same opaque
`conversation_id` throughout that exchange and supply `open_chat` if it is
about a particular archived chat. Your caller carries the conversation with
it. On OpenRouter the ID helps route turns to the same provider cache.
See the [tool reference](tools.md) for the argument schema.

```json
{
  "question": "Did we ever reverse that decision?",
  "conversation_id": "router-port-review",
  "messages": [
    {"role": "user", "content": "Why did we choose port 8080?"},
    {"role": "assistant", "content": "Port 8080 matched the router configuration."}
  ]
}
```

Set `handoff: true` when the calling agent will continue the work. Bondito
returns its answer and citations plus `handoff.gaps`. Each gap includes a
question, why it matters, and an artifact reference when Bondito has one.
The gap kind distinguishes an ambiguity in the question, a fact that needs
outside verification, and missing history coverage. An empty gap list means
Bondito did not identify anything material to check.

```json
{
  "handoff": {
    "gaps": [
      {
        "kind": "external_verification",
        "question": "Which release contains PR #42?",
        "why": "The chat records the decision and a PR mention.",
        "reference": "example/atlas#42"
      }
    ]
  }
}
```

The calling agent can finish with the cited answer or send what it finds as
the next `question`. For example, “I checked the release manifest. It lists
PR #42 in v2.4. What can we establish?” Reuse `handoff: true`, the earlier
turns, and `conversation_id`. Bondito attributes the new finding to the caller
or the source named in the question. If the service cannot produce a
structured handoff, the caller receives a partial result and any available
answer.

### Give Bondito a tool the caller can run

Register a named tool set once in your [Ragabond configuration](configuration.md#register-bondito-tool-sets).
Select it in `ask_mashy` with `"tool_set": "releases"`. You can also supply
an inline `tools` list for a single question. Each definition names the
tool, describes the read-only evidence it returns, and supplies an object
JSON Schema as `input_schema`. Supply a tool set or inline tools.

If Bondito needs outside evidence, it returns `outcome.status: "needs_tools"`
and up to four `tool_requests`, each with `id`, `name`, and `arguments`.
The calling agent checks the arguments against its tool's schema and decides
whether it is authorized to run the request. Bondito only proposes the call.
Supply the outcome in `tool_results` on your next question, with prior
`messages` and the same `conversation_id`. Omit the tool set on the
follow-up when you want a final answer using the evidence on hand.

```json
{
  "question": "Did the port change ship?",
  "conversation_id": "router-port-review",
  "messages": [
    {"role": "user", "content": "Did the port change ship?"},
    {"role": "assistant", "content": "I found the decision and need the release manifest."}
  ],
  "tool_results": [
    {
      "id": 1,
      "name": "release_status",
      "status": "ok",
      "content": "The Atlas v2.4 release manifest lists PR #42."
    }
  ]
}
```

Use `error` or `declined` when a lookup fails or you skip it. Send only
relevant evidence you can share with the configured model provider.
The caller owns the conversation and the tool credentials. Update both the
Ragabond MCP server and the Ragabond service to use caller tools.

## Ask for a project report

Ask “Give me a timeline of what I’ve been working on in this project.”
Your agent can use `analyze_history` with `request.action = "project_timeline"`
and the project name or key. Ragabond returns up to 32 conversations with dated
spans, citations and coverage from the last 30 days by default. A span runs
from the chat's start to its last recorded update. It can start before the
window and can include idle time.

For a catch-up, a decision's follow-through, recurring failures or a two-period
comparison, see the [project reports](tools.md#tool-project_brief).

## Chart your chat activity

Ask your agent to use Ragabond to chart the chats you started over the past
30 days. The `insights_activity_chart` tool counts chats by UTC day and
excludes subagents. In an MCP Apps host, select a day to see up to 32
matching chats with their titles, agents and IDs. You can ask the agent to
limit the chart to a particular machine.

The same tool returns rows, chart settings, coverage and warnings in a
regular MCP client. The chart and daily chat list use your existing Ragabond
history permissions and masking settings. If the current session started
before Ragabond offered charts, reconnect once to discover the app.
When building Ragabond from source, run `pnpm build` in `dashboard/` before
building the binary to include the app.

The chart and its day-by-day drill-down were tested in Chromium with the
[MCP Apps reference host v1.1.2](https://github.com/modelcontextprotocol/ext-apps/tree/v1.1.2/examples/basic-host).

## What your agent can do

Your agent can search chats, list conversations, read messages (`view` takes
a message ID, or a chat ID to open that chat at its first message) and available
attachments, and check whether history is current. It can also refresh history,
forget a chat, make backups, or download optional models when you request it.
The [MCP tool reference](tools.md) lists every tool and its parameters.

When your agent reads a message of a long chat with `view`, Ragabond adds the
chat's chapters: the places the conversation moved on, each with the message
it starts at, its range of message positions and the request that opened it,
quoted and masked like any other text Ragabond returns. Your agent can `view` a
chapter's first message to read from there. The list is not a complete
outline; chats of fewer than twelve turns have none. When the chat was
annotated (for example with **Summarize** in the dashboard), the chapters also
carry its summary and each chapter's title and one-line description, while the chat
still has those chapters. Reading chapters never calls a model.

Searching does not refresh the index. If new chats are missing, run
`mash index`; for ongoing updates, see
[keep history up to date](synchronization.md).

## Read saved attachments

Ask the agent to list attachments on a message and open the one you need.
Ragabond can retain attachments from Claude Code, Codex, and OpenCode; other
providers' attachments are not currently captured.

Embedded files are saved automatically when supported. To allow files referenced
from a directory on your machine, add that directory to your Ragabond configuration:

```toml
[attachments]
allowed_roots = ["/absolute/path/to/provider/attachments"]
share_files = false
```

Run `mash index` afterward. Missing or disallowed files may appear by name
without a readable copy. Files are not shared with your other machines by
default. Images and PDFs can contain sensitive information; review them before sharing.

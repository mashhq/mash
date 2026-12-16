# The `mash mcp` front: sessions that follow upgrades

[Documentation](../README.md) · [MCP](mcp.md)

An agent starts `mash mcp` once per session and may keep it for days. Before
this design, that process was the old build for the whole session: after an
upgrade it read the configuration with the old strict TOML schema, so the
first new key (`[analytics] time_zone`) failed every tool with
"unknown field `time_zone`, expected `executable`", until someone restarted
the agent's MCP connection.

Now `mash mcp` is a front. It holds the agent's stdio session and forwards MCP
to a back end, the installed `mash` started as `mash __mcp-back-end`, which is
the MCP server Mash always had. When the installed program changes, the
front swaps back ends and the session goes on.

## What clients do when the tool list changes

A swap can add, change or rename tools, which the front announces with
`notifications/tools/list_changed`. Measured on Xenia on 2026-12-16 with a toy
stdio server that adds a tool `beta` when `alpha` is called:

| Client | Re-fetches `tools/list`? | New tool callable in the same turn? |
| --- | --- | --- |
| Claude Code 2.1.317 (`-p`) | Yes, 1 s after the notification | Yes |
| Codex 0.177.4, defaults | No | No |
| Codex 0.177.4, `features.mcp_tool_list_changed = true` | Yes | Yes |

- Claude Code added `list_changed` in 2.1.0; since 2.1.267 tools added
  mid-session reach the model as deferred definitions, keeping the prompt
  cache; 2.1.271 rate-limits a server that sends it in a loop; 2.1.346
  honours it without the declared capability. In `-p` and the Agent SDK only
  tools are refreshed. A failed refresh keeps the earlier tools.
  ([CHANGELOG](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md),
  [MCP docs](https://code.claude.com/docs/en/mcp))
- Codex has it behind the feature `mcp_tool_list_changed`,
  `Stage::UnderDevelopment`, off by default (`codex-rs/features/src/lib.rs`,
  openai/codex b31c466ef0, PR #54656). It refreshes before the next tool
  binding, keeps the old catalog if a refresh fails, and waits 5 s between
  notification refreshes. Prompt and resource notifications are only logged.

So a client may keep the tool list it read at startup. That is why the front
owns one tool whose name and schema never change, `mash_call`, which calls any
tool by name.

## Prior art

- Stdio MCP reload proxies. [synf](https://github.com/ezyang/synf) caches the
  client's `initialize`, replays it to the new child, swallows the duplicate
  answer, re-sends `notifications/initialized` and sends `list_changed`.
  [mcpmon](https://github.com/neilopet/mcpmon) holds requests during a
  restart. mcp-stdio-proxy-reloadable watches the binary's modification time.
  mcp-revolver starts the replacement before stopping the live child and
  keeps the old one if it fails.
- [codex-mcp-hotload](https://socket.dev/npm/package/codex-mcp-hotload)
  offers a stable call-by-name meta-tool for exactly the Codex case, and
  Docker's MCP gateway uses stable `mcp-find`/`mcp-add` tools the same way.
- Language servers leave it to the editor: LSP has no message for a binary
  that changed under the server. vscode-go restarts gopls itself after
  installing it; rust-analyzer leaves it to "Restart Server".
- Daemons: nginx's USR2 upgrade runs the new master beside the old one and
  retires the old only once the new is up, with rollback if it fails.

## How the front works

**Which back end.** `MASH_BIN` when it names a program, as the plugin's hooks
read it; otherwise the program the agent started, from `argv[0]`, made
absolute at start. The hooks fall back to `mash` on `PATH`; the front does
not, because an agent's registration (written by `init`, or by the desktop
app for its own copy) names the installed program by path, and a `mash` on
`PATH` may be another build. The path is kept as written, so a link such as
`~/.local/bin/mash` is followed afresh at every check.

**Detecting an upgrade.** Before forwarding each request, the front reads the
file's identity: its canonical target, size and modification time, and on
Unix its device and inode. A `stat` per request costs microseconds. On
Windows, where a running `mash` moves its file aside and copies it back so
installers can replace it, size and modification time survive the copy.

**Swapping.**

1. Stop admitting: later requests wait, in order. Cancellations and answers
   for calls already running still pass.
2. Let calls already sent finish, including writes queued behind the back
   end's write gate. There is no limit on the wait: a running `index` is never
   abandoned, and its progress notifications keep flowing.
3. Start the new back end beside the old, idle one, and replay the client's
   `initialize` parameters and `notifications/initialized`.
4. If it answers within 20 seconds, retire the old one (close its input; kill
   it if it has not exited 10 seconds later), send `tools/list_changed`, and
   release the waiting requests to the new one.
5. If it does not, the request that found the change gets a typed error
   (kind `internal`, retryable) naming the program, its exit status and the
   start of its standard error. The old back end, which never stopped, stays,
   and every later tool result carries a note that it came from the build
   already running. The next change to the file is tried again. With no back
   end at all (the first start failed, or the one running crashed), each
   request tries again at most every five seconds and gets the error
   meanwhile.

A back end that exits with calls in flight fails those calls with a typed
error, and the next request starts another. When the client closes its
input, the front closes the back end's and passes on its answers until it
exits, so work it accepted is neither cut short nor left unanswered.

**`mash_call(tool, arguments)`.** The front adds it to the last page of every
`tools/list` answer and turns a call to it into `tools/call` for `tool` on the
current back end, keeping the request's `_meta`, so progress tokens still
work. The back end decides what exists: a lean back end refuses tools outside
the lean set through `mash_call` too.

**Initialization.** The front answers `initialize` with the back end's answer
plus `tools.listChanged: true`. If no back end starts, it still answers, with
instructions that name the failure, lists only `mash_call`, and sends
`list_changed` once one starts.

**Identifiers.** The front numbers every request it sends a back end and maps
answers back to the client's identifiers, so its own replayed `initialize`
never collides with the client's and a cancellation reaches the right call.
Requests a back end sends the client are mapped the same way.

The code is `crates/mash-mcp/src/front/`. Messages are a typed JSON-RPC
envelope with opaque parameters and results: the front forwards what it does
not own unchanged, including fields a newer back end or client adds.

## The contract

A front started days ago serves every newer back end, so what passes between
them is frozen in `crates/mash-mcp/front.json`: the launch (program, the
`__mcp-back-end` argument and the options passed through: `--lean`,
`--config`, `--models-dir`), the handshake (MCP `initialize` over
newline-delimited stdio, answered within 20 seconds, nothing but protocol on
standard output), the passthrough (what the front answers, sends and
renumbers; everything else is forwarded unchanged), `mash_call`'s definition,
and the back-end tools the front's guidance relies on (`help`).

The ordinary tools are not part of it. They may change and be renamed
freely; clients learn of them through `list_changed`, `help` and `mash_call`.

| Test | Proves |
| --- | --- |
| `crates/mash-mcp/src/front/tests.rs` | The front launches back ends only as listed, waits the listed time, and serves exactly the listed `mash_call`. |
| `cli/tests/front_contract.rs` | The `mash` executable starts as the listed back end, full and lean, answers `initialize` in time, writes only JSON-RPC, and serves `help`; `mash mcp` fronts for it and offers `mash_call`. |
| `crates/mash-mcp/tests/front/` | A session lives through upgrades of a fake back end swapped between calls: calls in flight finish on the old build, a write during the swap runs on the new one, `list_changed` comes between them, `mash_call` reaches a new tool, a broken build is reported and the old one kept with a note, a crashed back end is replaced, a session that starts broken recovers, and a call running when the client closes its input is still answered. |

Grow the contract; never rename, remove or retype what it lists, because
fronts already running on other machines would break. Do not edit the file to
make a failing test pass.

## Checked with real agents

On 2026-12-16, on Xenia, a throwaway installation (`mash` debug builds of this
change in a scratch directory, with a home and configuration of their own and
no service) was registered only for the run: with `--strict-mcp-config` for
Claude Code and `-c mcp_servers…` overrides for Codex, leaving both agents'
own configuration untouched. In one session the agent called `help`, ran a
command that installed v2 (the same build plus a test-only tool
`upgrade_probe`), called `help` and `upgrade_probe`, installed a v3 that exits
at once with "unknown field `time_zone`", and called `upgrade_probe` twice.

| Client | Existing tool served by v2 | New tool reached | Broken v3 |
| --- | --- | --- | --- |
| Claude Code 2.1.317 (`claude -p`) | Yes | Directly: `upgrade_probe` appeared after `list_changed` | Clear error naming the exit status and message; the next call answered by v2 with the note |
| Codex 0.177.4 (`codex exec`, default features) | Yes | Through `mash_call`; Codex kept its startup tool list | Same |
| GitHub Copilot CLI, Cursor CLI, OpenCode | Not checked: not installed on Xenia | | |

## Costs and limits

- One more process per session: the front is small and idle; the back end is
  the process there was before.
- After an upgrade, requests wait behind calls already running, which for a
  long `index` can be minutes.
- The front itself is never upgraded mid-session. A change to it reaches a
  session only when the agent restarts it, hence the frozen contract.
- Restart the session after changing its startup options (`--config`,
  `--models-dir`, `--lean`): they are the front's, passed to each back end.
- The back end's `instructions` are read once, at `initialize`; a swap cannot
  change what the client already holds.

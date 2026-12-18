# Mash MCP

Read the root guide first. Use the [CLI guide](../../cli/AGENTS.md) for shared command behavior.

- Use the official Rust MCP SDK (rmcp) for the stdio server and call the same typed application core as the CLI.
  Keep CLI argument parsing/output and MCP protocol handling in thin wrappers;
  MCP must not construct CLI arguments or call CLI handlers.

- CLI and MCP call the typed application core, which accesses the authenticated
  service. `mash mcp` is a thin front that holds the agent's stdio session
  and forwards MCP to the installed `mash` in the internal `__mcp-back-end`
  mode, which serves the tools in one process. When the installed program
  changes, the front lets running calls finish, starts the new build, sends
  `tools/list_changed`, and keeps the session; a build that fails to start
  is reported, never silently replaced by the old one. The front reads no
  configuration and knows no tool but `mash_call`, its frozen way to reach
  tools a client's cached list lacks. Only the front's contract with back
  ends (`crates/mash-mcp/front.json`) is frozen: grow it, never rename,
  remove or retype it; ordinary tools change freely. See
  `docs/internal/mcp-front.md`.

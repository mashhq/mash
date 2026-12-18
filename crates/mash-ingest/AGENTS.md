# Source discovery and history readers

Read the root guide first. For durable history publishing and receipts, also read the [service](../mash-server/AGENTS.md) and [protocol models](../../protocol/AGENTS.md) guides.

- Support opt-in debounced synchronization only with `index --watch` in a
  separate process, plus the plugin's throttled one-shot SessionStart catch-up
  (a detached incremental `mash index`, opt-out with `MASH_AUTO_INDEX=off`). MCP reads the refreshed index and permits explicit indexing;
  it does not own watchers. `mash-fleet` may explicitly install opt-in user
  systemd/launchd supervision for `index --watch`; local setup never installs it.
  Superseded long-lived
  runtimes refuse new writes; already admitted operations may finish.
- Use concrete, enum-selected history adapters with typed input models. The
  provider set includes Claude Code, Codex, OpenCode, GitHub Copilot, Cursor,
  and Antigravity, plus one concrete `custom` inbox adapter for agent chats
  exported by other agents. Its versioned Rust contract admits only normalized
  chats and messages: atomic JSON snapshots or committed JSONL prefixes under
  per-exporter folders in `~/.mash/inbox`. Keep exporter identities namespaced,
  incomplete sources retained, and files, messages and diagnostics bounded.
  The independent Python `mash.exporter` package writes this contract, using
  Pydantic and filelock without depending on `mash-insights`;
  Rust-generated schema and fixtures are tested from both languages. It is not
  a service client, a daemon or a registry of third-party adapters. Non-agent
  content remains outside the product boundary.
  Read upstream application databases without writing to them; respect their
  WAL files and session identities. Keep provider settings in the enum-keyed
  collection shared by configuration, routing, watching, and ingestion. Do not
  add provider traits, registries, plugin systems, or guessed format aliases.

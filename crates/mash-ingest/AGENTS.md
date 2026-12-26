# Source discovery and history readers

Read the root guide first. For durable history publishing and receipts, also read the [service](../mash-server/AGENTS.md) and [protocol models](../../protocol/AGENTS.md) guides.

- Support opt-in debounced synchronization only with `index --watch` in a
  separate process, plus the plugin's throttled one-shot SessionStart catch-up
  (a detached incremental `mash index`, opt-out with `MASH_AUTO_INDEX=off`). MCP reads the refreshed index and permits explicit indexing;
  it does not own watchers. `mash-fleet` may explicitly install opt-in user
  systemd/launchd supervision for `index --watch`; local setup never installs it.
  Superseded long-lived
  runtimes refuse new writes; already admitted operations may finish.
- Discover and configure readers through the supervised [process connector
  framework](../../docs/internal/connectors.md). Distributions include Claude
  Code, Codex, OpenCode, GitHub Copilot, Cursor, Grok Build and Antigravity. Use the same
  manifests and wire protocol for every package. Keep provider-specific source
  parsing and watch logic in the connector programs. Preserve the six historical
  provider IDs and existing source identities at the canonical boundary.
- Read upstream application databases without writing to them. Respect their
  WAL files and session identities. Mash owns canonical identity, masking,
  checkpoints, mutations and publication. Keep the existing custom inbox and
  Python `mash.connector` working through upgrades. Non-agent content remains
  outside the product boundary.
- Python connectors live in `connector-sdk/` and are built on its SDK. When
  writing or reviewing that Python, follow the Python conventions skill at
  `.agents/skills/python-coding-conventions/SKILL.md` (also linked under
  `.claude/skills` and `.codex/skills`); the root guide's Python conventions
  section states the repository exceptions that take precedence.

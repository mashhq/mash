# Agent integration reference

[Documentation](../README.md) · [Project home](../../README.md)

Discover local setup and inspect agent wiring without requiring search readiness:

```bash
mash status --installation
mash status --installation --agent codex --agent claude-code
mash status --installation --agent codex --probe
```

The first command inspects local Codex, Claude Code, GitHub Copilot CLI,
OpenCode, Antigravity CLI and Cursor user settings, installed
Mash plugin/skill files, bundled hooks, hook trust records and the stdio MCP
registration. Findings include the inspected path and a repair suggestion.
The `resources` section checks the selected local database's schema, lists every
supported provider with configured roots, root accessibility and recorded scan
results. Missing scan evidence is not a successful connection check.
Use `status --shared` for shared readiness and `status --coverage` for
retained provider coverage. Missing default history directories may simply mean
that provider is not used on this machine.
The report also includes `resources.silver` and flags pending, incomplete or
unverified history. A completed provider scan can coexist with older source
checkpoints; matching the binary's database schema alone does not certify them.
An agent is expected when it is named with `--agent` (which also limits the
report to the named agents), when `mash init` recorded connecting it under
`[agents] connected` in the node configuration, or when its own settings have an
enabled plugin or an MCP registration. A recorded agent stays expected after its
registration disappears, and its MCP finding names the exact `mcp add` command.
A CLI-only installation is valid. When any expected agent needs attention, the
command still prints the report and exits with status 1, so scripts can check
wiring; resource findings such as Qdrant do not affect the exit status.
`clients[].expectation` shows why an agent was expected. `summary.clients[].connection`
is `full` (expected, nothing needing attention), `mcp-only` (a usable MCP
registration, with the plugin or another part needing attention) or `none`.
`missing` lists the parts not installed (`mcp`, `plugin`), and each client's
`next_action` names its repair: installing the agent CLI, the MCP finding's
remediation, or the online plugin commands. `summary.next_action` names what
would make progress, or is null when there is nothing to do: the first named
agent's repair (prefixed with its name) when `--agent` is given, otherwise
starting Qdrant when the `qdrant` resource finding says it does not answer,
`mash init` for a missing MCP registration, or the agent's own plugin commands
when only the plugin is missing. Those need network access; the Mash MCP tools
are available without the plugin, which adds the history skill and session hooks.
A registration whose executable is missing names the command and the exact
`mcp remove` and `mcp add` commands, and the probe reports it as skipped. The
probe checks the MCP handshake and help contract only, not search readiness;
when it passes, the MCP finding says so and drops its probe suggestion.
The dashboard's per-agent `connected` remains true only for `full`.

`mash init` checks an existing user-level registration before keeping it. If
its command is missing, not executable or another binary than the running
`mash`, init removes it and adds the current binary through the agent CLI and
reports `"state": "replaced"` with the old command as `stale`. If removal fails,
it reports `"state": "stale"` with the exact commands and exits 1. Registrations
it cannot resolve without the agent's own environment expansion are left alone.
Each agent outcome lists the settings `files` its CLI edits and the `undo`
commands; init then records the agents whose MCP registration is in place,
appending the `[agents]` table so existing comments are kept.
Ordinary `status` includes a compact installation summary, and `--help` (also
`help` and subcommand help) adds a short warning when local checks find an
incomplete integration or an incompatible/unreadable local index. Help respects
`--db`, prints plain text and does not start subprocesses. Schema checks never migrate
the index. A missing index alone cannot distinguish a fresh setup from an
interrupted upgrade; recover retained history before indexing after an upgrade
failure.
An upgrade marker is reported even if the active database is absent. Diagnostics
never clear it: first distinguish a running upgrade from an interrupted cutover
and recover the retained database/attachments before retrying.
Detected clients with no enabled Mash integration appear in `summary.unconfigured`.
The `summary.connection_note` explains why this is valid for dashboard and
terminal search. Optional connections do not generate a help warning.

Installation inspection works without a valid Mash configuration, index or
models. It never installs plugins, trusts hooks, modifies agent settings or
downloads models. `--probe` explicitly executes each configured user-level stdio
command with its arguments/environment, using a ten-second deadline for MCP
initialization and a Mash `help` contract check. Only probe commands run: hook
scripts and indexing/search tools are never invoked. A configured `--watch` is
not probed. Private launchers can have their own startup effects; inspect those
before probing. Arguments, environment values and child stderr are not printed.

These are observations of user settings on the current machine. Project overrides
are reported as unverified and suppress the user-level MCP probe; managed policy,
client profiles, remote clients and other agent integrations are not certified.
Multiple cached Codex versions are ambiguous, not evidence that a particular
version is active. A Codex trust record does not prove its hash still matches:
review current hooks with `/hooks`. A successful probe checks a **new** process,
not an existing agent connection or actual hook execution. Restart clients after
repairs. Use the exit status for expected agents, and `summary.attention` and
the individual states for resource findings.

Client-format references: [Codex plugins](https://developers.openai.com/plugins/build/plugins)
and [Codex hook trust](https://learn.chatgpt.com/docs/hooks).

`plugins/mash` packages a shared `history` skill for both clients. It prefers
Mash MCP, falls back to the CLI when MCP is unavailable, and guides chat
discovery, scoped message searches and evidence-backed answers about past
decisions. It uses the existing Mash connection rather than starting a duplicate
MCP server. The plugin requires a configured Mash executable/index; install and
connect Mash using the [installation guide](../installation.md). Its hooks add
session recall and prompt hints, and start a throttled
background indexing pass on session start. `MASH_AUTO_INDEX=off` disables that
pass. The plugin never downloads models.

`mash init` installs the plugin from the `mashhq/mash` marketplace. From a
clone of this repository, install the local plugin instead:

```bash
codex plugin marketplace add .
codex plugin add mash@mash

claude plugin marketplace add "$PWD"
claude plugin install mash@mash
```

If Claude Code does not already have the Mash MCP connection, register it:

```bash
claude mcp add --scope user mash -- /absolute/path/to/build/debug/mash mcp
```

Use your private node-environment launcher as the command when credentials or
custom index paths are needed, as in [development setup](development.md#using-mash-in-codex-during-development). The skill uses
`mash-dev` when available for CLI fallback, otherwise the normal Mash executable.

Restart the client after installation. In Claude Code, invoke
`/mash:mash-history`; in Codex, select the plugin's `mash-history` skill or let it activate
for requests about past chats. For developing the Claude plugin directly,
use `claude --plugin-dir ./plugins/mash` instead of installing it. After edits,
reload the plugin or start a new session; installed copies may require a
marketplace/plugin refresh. Rebuilding the Mash binary and reloading skill files
are separate operations.

### Session recall

`plugins/mash/hooks/hooks.json` runs `session_start.py` on SessionStart
(`startup|resume|clear|compact`). It resolves the session's project (the Git
toplevel of `cwd` and its `origin` URL, matched against each chat's recorded
project and repository) and adds at most 2,000 characters of context: this
project's most recent agent chats with copyable `view` lookups, excluding the current session. It also calls local MCP `recall_records` for up to three established current project records, with a 750 ms sub-deadline and 4,096-byte response budget. It needs no models or current lexical views, and it fails open: any
error, missing executable or index, or its 3-second deadline yields no output and
exit status 0. The executable is `$MASH_BIN`, else `mash-dev`, else `mash`.

On UserPromptSubmit it also runs `prompt_recall.py`, which reads only the prompt
and never calls Mash. A prompt that looks back at earlier work ("yesterday",
"do you remember", "what did we decide", "where did we leave off", "the diagram
we made") gets a short note to search Mash history before answering or asking.
A prompt that names an outside person, PR, issue or ticket ("aaron's changes",
"PR 183", "#1394", "MASH-42") gets a softer note to search only if the agent does
not recognize it. Slash commands, pasted content and fenced code are ignored. It
fails open, and `MASH_PROMPT_RECALL=off` disables it.

On PreToolUse for `Read` it runs `file_context.py`. When the file is inside the
project and at least 1,500 bytes, it runs one local lexical
`search --unit chats --intent exact-mention` for the project-relative path,
scoped to the project's repository (else its path), and adds up to four earlier
chats that mention it, with a dated excerpt and `view` lookup, within 1,200
characters. Each file is shown once per session; the shown paths live in
`<recall state>/sessions/`, and session files older than a week are removed. It
can also show current records mentioning that exact relative path. Record hints
remain available when lexical views are unavailable. Atomic per-file claim markers
prevent duplicate hints from concurrent reads and distinguish files in different
projects. The hook has a 2-second deadline, fails open, and
`MASH_FILE_RECALL=off` disables it.

`MASH_RECORD_RECALL=off` disables record context in both hooks, retaining chat hints.

Hook throttling and per-session file hints live in
`~/.mash/recall/` (override with `MASH_RECALL_STATE_DIR`). Throttling state is replaced atomically;
file hints use exclusive marker creation and skip repeat lookups once shown.
The scripts use only the Python 3.9+
standard library. Codex runs the same `hooks/hooks.json` once you trust the
plugin's hooks (`/hooks`); it sets `CLAUDE_PLUGIN_ROOT` for compatibility.

Check the hooks with:

```bash
cd plugins/mash/hooks
uv tool run --from ruff ruff check . && uv tool run --from ruff ruff format --check .
uv tool run ty check .
uv run --no-project python -m unittest discover -s tests
```

The manifests/catalogues follow the official
[Codex plugin format](https://developers.openai.com/plugins/build/plugins) and
[Claude Code marketplace format](https://code.claude.com/docs/en/plugin-marketplaces).

## Windows executable replacement

On Windows, long-lived
commands (`mash mcp`, `mash index --watch`, `mash-server`) move their running executable
aside (`.mash-running-<pid>.exe`) and leave a copy at the installed path, so
installers can replace `mash.exe` while an agent is connected; reconnect
afterwards. Between those two renames the installed path is briefly absent;
set `MASH_KEEP_EXECUTABLE=1` where Mash starts constantly, such as test
runners. Windows identifies the installed executable by size and modification
time, so a same-size replacement within one timestamp tick would not be noticed
as an upgrade. WSL works like Linux.

## GitHub Copilot CLI plugin

Observed with Copilot CLI 1.0.106 on 2026-11-20, by loading probe plugins with
`--plugin-dir` and reading what the model reported and what the hooks received.

- **Manifest.** Copilot reads `.github/plugin/plugin.json` before
  `.claude-plugin/plugin.json`, so `plugins/mash` carries one for it that
  names `hooks/copilot.json`. Only that hooks file runs; the Claude-format
  `hooks/hooks.json` is not loaded as well. The repository's
  `.claude-plugin/marketplace.json` serves as Copilot's marketplace too.
- **Why it has its own hooks file.** Copilot also runs Claude-format hooks
  (PascalCase events, nested matcher groups, `${CLAUDE_PLUGIN_ROOT}`), but it
  drops `hookSpecificOutput.additionalContext` for `SessionStart` and
  `UserPromptSubmit`, so recall and reminders never reach the model that way.
  Its own events honour a top-level `additionalContext` for `sessionStart`,
  `userPromptSubmitted` and `postToolUse`.
- **Payloads.** Its own events send camelCase fields (`sessionId`, `toolName`,
  `toolArgs`) and call the file tool `view` with a `path`.
  `recall_common.from_host` turns that into the shape the hooks read and marks
  the payload, and `recall_common.reply` answers in the shape each host
  honours. The hooks tell the hosts apart by payload shape, never by
  environment: Copilot sets `CLAUDE_PLUGIN_ROOT` too, and an agent started
  from another agent inherits the other's variables.
- **File recall** runs on `postToolUse` for `view`, because that is where
  Copilot documents added context for a tool; a failing `preToolUse` hook
  would also deny the read.
- **Citing its own session.** Copilot keeps a session in
  `<session-state>/<sessionId>/events.jsonl`; `records::live` finds it there.
  `--version-info` lists the hosts whose running sessions can be cited under
  `session_citations`, and the hooks tell Copilot to save only when `copilot`
  is listed, since a plugin can be newer than its binary.
- **Setup and inspection.** `mash init` connects Copilot with
  `copilot mcp add mash -- <mash> mcp` (user level; the command has no scope
  flag) and `copilot plugin marketplace add` then `copilot plugin install
  mash@mash`. `mash status --installation` reads `~/.copilot` (or
  `COPILOT_HOME`): the registration in `mcp-config.json`, where
  `"type": "local"` is a stdio process, and `installedPlugins` in
  `config.json`. That file opens with `//` comment lines before its JSON
  object and holds sign-in tokens, so only the plugin entries are parsed and
  nothing from it is reported. The entry's `cache_path` is taken as the plugin
  root (for a directory marketplace it may be the source directory); the
  manifest, skill stamp and `hooks/copilot.json` bash commands are checked
  there. A workspace `.mcp.json` or `.github/mcp.json` that names `mash` is
  reported as a possible override.
- **Not done.** Memory backfill never runs Copilot headless, since each review
  would spend premium requests: `--backfill-memory copilot` is refused and the
  wizard does not offer it. A Mash server switched off with `copilot mcp
  disable` is not detected. The PowerShell hook commands are untested on
  Windows.

## OpenCode plugin

Observed with OpenCode 1.18.10 on 2026-11-29, in a throwaway home on macOS.
OpenCode 2 (2.4.1 is what Homebrew installs) is a rewrite: see the end of
this section.
OpenCode differs from the other three in ways that shape the integration:

- **Commands.** `opencode mcp add mash -- <mash> mcp` and
  `opencode plugin -g <directory>` are non-interactive and idempotent (adding
  again replaces the server; the plugin path is listed once). There is no
  `mcp get`, `mcp remove`, plugin list or plugin remove, and no marketplace.
  Both write the global config: `$XDG_CONFIG_HOME/opencode/opencode.jsonc`
  when no config exists, otherwise the existing `opencode.json`. The server is
  `mcp.mash = {"type": "local", "command": [<mash>, "mcp"]}`; the plugin is an
  absolute path appended to `plugin`.
- **The bundle.** Because nothing can be installed from a marketplace,
  `mash init` writes the plugin into `~/.mash/plugin/opencode` from files
  built into the binary (`app/core/setup/bundle.rs`; a test compares its table
  with `plugins/mash/skills`, the hook scripts and `plugins/mash/opencode`).
  It is rewritten on every `mash init`. A `version` file holds a digest of the
  contents, so an upgrade that leaves the plugin unchanged leaves the folder
  current. `package.json` takes the plugin version from the skill stamp.
- **Skills.** OpenCode has no plugin namespace, so each skill is written as
  `mash-NAME` (folder and frontmatter `name`, which OpenCode requires to
  match) and `/mash:NAME` in the text becomes `/mash-NAME`. The module's
  `config` hook adds the folder's `skills` directory to `config.skills.paths`.
- **Hooks.** `plugins/mash/opencode/index.js` runs the same Python scripts
  with the Claude-shaped payload plus `mash_host: "opencode"`, and reads
  `hookSpecificOutput.additionalContext`. `session.created` starts
  `session_start.py` (a resumed session starts it on its first message);
  `chat.message` runs `prompt_recall.py` and pushes one synthetic text part
  holding both texts; `tool.execute.after` for `read` runs `file_context.py`
  and appends to the tool's output. Sessions with a `parentID` are skipped.
  Timeouts are those of `hooks/hooks.json`; every error adds nothing.
- **Citing its own session.** `mash` has no transcript reader for a running
  OpenCode session, so `opencode` is not in `session_citations` and the hooks
  do not tell OpenCode to save by session ID.
- **Setup and inspection.** With no `mcp get`, `mash init` decides from the
  config Mash reads (`app/core/installation/opencode.rs`): absent, add;
  another binary, add again (reported as replaced); otherwise leave. Both
  commands run from the home directory. `mash status --installation` reads
  both config files as JSON with comments (the `.jsonc` over the `.json`,
  plugin lists joined), honours `XDG_CONFIG_HOME`, and checks that `plugin`
  names the bundle and that the bundle is current and whole.
- **Removal.** `Agent::remove_mcp` and `remove_plugin` return
  `Removal::ByHand` with the entry to delete; `mash uninstall` reports those
  steps as `by-hand`, removes `~/.mash/plugin`, and never edits the config.
- **Not done.** `tool.execute.after` was not exercised with a model: the tool
  name `read` and `args.filePath` come from OpenCode's types. Memory backfill
  refuses OpenCode. A project `.opencode/` config is not inspected, only
  `opencode.json(c)` in the working directory. Windows is untested.
- **OpenCode 2.** From its 2.4.1 source and guides, and runs against 2.4.1
  in the Mac VM. `opencode plugin -g` is gone and V1 plugin implementations
  do not run. `opencode plugin add` takes an npm or Git package only (a
  local folder can only be named in the config by hand), installs it under
  `~/.cache/opencode/npm/` and lists the specification under `plugins`.
  `opencode mcp add` writes to the working directory's config unless given
  `--global`, under `mcp.servers.NAME`, with `disabled` for V1's `enabled`;
  V2 still reads V1's `mcp.NAME`. So `setup/opencode.rs` asks
  `opencode --version` (`opencode v2.4.1`; V1 prints the bare number), and
  for 2 or later passes `--global`, writes the same folder, and runs
  `opencode plugin add 'github:OWNER/REPO#REF::path:plugins/mash/opencode2'`
  (`--marketplace`, `#main` by default: a branch is followed, so OpenCode
  updates the package itself). `plugins/mash/opencode2/index.js` is that
  package: no dependencies, a default export of `{ id: "mash", setup }`
  (the SDK's `Plugin.define` returns its argument). It reads skills and runs
  the scripts from `~/.mash/plugin/opencode`: `ctx.skill.transform` adds the
  skills, `ctx.session.hook("prompt")` runs the session and prompt scripts
  and keeps their text for the turn, `ctx.session.hook("context")` pushes it
  onto `event.system` for each model call (the stored prompt is untouched),
  and `ctx.tool.hook("execute.after")` appends the file note to a completed
  `read` (input `path`, made absolute against `ctx.location.directory`).
  `installation/opencode.rs` reads both config shapes and takes a `plugins`
  entry ending in `::path:plugins/mash/opencode2` as the plugin, checked
  through the folder. `tests/test_opencode2.py` runs the package in Node.
  Checked live (2026-11-29, 2.4.1, scripted model): `mash init` connected
  both steps and a second run changed nothing; the model's requests carried
  the session recall and prompt nudge as system text, the 13 skills, and the
  file note on the `read` result; the stored prompt was unchanged; the
  `mash` server showed as connected (2.x offers MCP tools through its
  `execute` tool). A leftover V1 folder entry only logs a load warning.
  History: 2.4 keeps an assistant message's parts in `session_part` and may
  leave `session_v2.title` null; `mash-silver`'s `opencode/stored.rs` reads
  the parts, and before that `mash index` stopped on such a database.
  Not handled: a V1 config kept across an upgrade to V2 still looks fully
  connected until `mash init` is rerun, because the report runs no agent
  CLI. Windows is untested.

## Antigravity plugin

The `agy` commands and files below were observed with agy 1.5.19 on
2026-11-29, signed out, in a throwaway home on macOS. Nothing about a running
session could be observed: the hook payloads and replies are from Google's
documentation only.

- **Commands.** `agy mcp add mash -- <mash> mcp` ("add or update"; flags go
  before the name, and `--` lets the command's own arguments start with `-`)
  writes `~/.gemini/config/mcp_config.json`:
  `mcpServers.mash = {"args": ["mcp"], "command": <mash>, "disabled": false}`.
  `agy mcp remove mash` leaves `{"mcpServers": {}}` and exits 1 when there is
  no such server; `agy mcp disable mash` sets `disabled`. There is no
  `mcp get`. `agy plugin install <directory>` copies the whole folder,
  unknown files included, to `~/.gemini/config/plugins/<name>/` and replaces
  an earlier copy; `agy plugin uninstall mash` removes it and exits 0 even
  when nothing is installed. `agy plugin disable mash` and `enable` write
  `~/.gemini/config/config.json`: `plugins.mash.enabled`. All are
  non-interactive.
- **The bundle.** `mash init` writes `~/.mash/plugin/antigravity` from files
  built into the binary (`app/core/setup/bundle.rs`, `Kind::Antigravity`):
  `.antigravity-plugin/plugin.json` (from `plugins/mash/antigravity`, with the
  plugin version), `assets/logo.svg` (a copy of `dashboard/public/mash-mark.svg`), `hooks.json`, the hook scripts,
  and the skills renamed `mash-NAME` as for OpenCode. `agy plugin validate
  --strict` passes on it. It carries no
  `mcp_config.json`: a plugin's server does not appear in `agy mcp list`, and
  the path of `mash` belongs in the `mcp add` registration.
- **Installed copy.** Antigravity loads its copy, not Mash's folder. The
  `version` marker is copied with everything else, so
  `mash status --installation` judges the copy with the same digest
  (`app/core/installation/antigravity.rs`), and `mash init` runs
  `agy plugin install` again only when the copy differs. A disabled plugin is
  reported with `agy plugin enable mash` and left disabled.
- **Hooks.** `hooks.json` is `{"mash": {EVENT: [{"type": "command", "command",
  "timeout"}]}}`. Commands are relative (`sh ./hooks/python.sh
  ./hooks/session_start.py`) because Antigravity runs them in the plugin
  folder and `agy plugin validate` warns that older versions set no
  `${PLUGIN_ROOT}`. `SessionStart` runs `session_start.py`; `PreInvocation`,
  which fires before every model call, runs `prompt_recall.py`.
  `recall_common.from_antigravity` maps `conversationId` to `session_id`, the
  first of `workspacePaths` to `cwd`, and `lastUserInput` to `prompt` only
  when `invocationNum` is 0. The reply is
  `{"injectSteps": [{"systemMessage": {"systemMessage": TEXT}}]}`, or `{}`
  with nothing to add. `PostToolUse`, nested under the matcher
  `read_file|view_file` (the form `agy plugin validate --strict` accepts),
  runs `file_context.py`: `toolCall` is `{"name", "id", "args"}` and the CLI
  reads with `read_file` and names the file `Path`. This event must print
  `{}`: signed in to Gemini, the CLI rejects anything else and logs
  `post-tool hook ... failed: ... unknown field "injectSteps"` (also for
  `additionalContext` and `hookSpecificOutput`). So `file_context.py` leaves
  its note in `~/.mash/recall/pending/` (`recall_common.leave`), keyed by the
  conversation, and `prompt_recall.py` hands it over (`collect`) at the
  `PreInvocation` that runs before the model call following the tool.
- **Citing its own session.** `antigravity` is not in `session_citations`, so
  the hooks never tell Antigravity to save by session ID.
- **Setup and removal.** Both setup commands run from the home directory.
  `Agent::remove_mcp` and `remove_plugin` are `Removal::Command`, which
  `mash uninstall` runs; it also removes `~/.mash/plugin`.
- **Checked.** With agy 1.5.19, `"modelProvider": "gemini"` in
  `~/.gemini/antigravity-cli/settings.json`, a placeholder `GEMINI_API_KEY`
  and `GOOGLE_GEMINI_BASE_URL` naming a local server that scripts the model's
  replies, all three hooks ran and their text reached the model. In that
  mode alone the CLI also took `injectSteps` from `PostToolUse`, which is
  why the first version replied there. The payload fields above are the ones
  it sent.
- **Checked with Gemini (2026-11-29).** agy 1.5.19 on macOS after `mash
  init` from main, `"modelProvider": "gemini"` and a real `GEMINI_API_KEY`
  (`--model gemini-3.6-flash-low`; the default model has no free-tier
  quota): `agy plugin list` showed 13 skills and the hooks, the model quoted
  the session recall and the prompt nudge, listed the 13 `mash-` skills and
  called the `mash` server's search. With the hand-over, the file-read note
  is in the conversation's transcript as a system message between the
  `read_file` step and the next model response, and a stub delivered the
  same way was quoted by the model.
- **Not done.** The Antigravity app and IDE: whether they run plugin hooks,
  and their `view_file` tool with `AbsolutePath`, are from the documentation
  only. A session signed in with a Google account has not been tried. A workspace-level MCP override is
  not looked for. Another configuration directory than `~/.gemini/config` is
  not supported. Memory backfill refuses Antigravity. Windows is untested.

## Cursor plugin

Cursor is the one agent whose own files `mash init` writes, as a stated
exception to connecting agents only through their own commands (decided
2026-11-29; `AGENTS.md` records it). The CLI facts below were observed with
cursor-agent 2026.11.22 on 2026-11-29, signed out, in a throwaway macOS VM's
own home (a temporary `HOME` cannot reach the login keychain, and every
command then fails). Signed out, nothing about plugins, skills or hooks could
be observed: those shapes are from Cursor's documentation only.

- **Why Mash writes the files.** The CLI's `mcp` commands are `login`,
  `list`, `list-tools`, `enable` and `disable`: none adds or removes a
  server. Its `plugin` commands are `marketplace add|list|remove|update`
  (signed in only): none installs one. `--plugin-dir` loads a folder for one
  run.
- **Finding Cursor.** `Agent::Cursor` (`cursor`) is present when
  `cursor-agent` or the editor's `cursor` command is found, or `~/.cursor`
  exists (`setup::present`). The CLI's other name, `agent`, is too generic
  to look for. `Agent::connects_through_cli` is false for Cursor only: no
  report advises installing its CLI. A test's stand-in search path
  (`agent_path`) never consults `~/.cursor`.
- **The MCP entry.** `app/core/setup/cursor/mcp.rs` merges
  `mcpServers.mash = {"type": "stdio", "command": <mash>, "args": [.., "mcp"]}`
  into `~/.cursor/mcp.json`. Other members are kept as the text they were
  read as, in their order; the file is replaced in one rename, mode 0600,
  through a link to its target. A file that is not a JSON object, or whose
  `mcpServers` is not one, is not written and the step fails with the
  reason. A stale entry (a missing or different executable) is replaced
  where it was. Removal deletes the `mash` member only and leaves
  `"mcpServers": {}`.
- **Approval.** Observed: after the file is written, `cursor-agent mcp list`
  prints `mash: not loaded (needs approval)`. `cursor-agent mcp enable mash`
  prints `✓ Enabled and approved MCP server: mash`, exits 0 signed out, and
  writes `~/.cursor/projects/<folder>/mcp-approvals.json`
  (`["mash-<hash>"]`; `<folder>` was the home directory's name, and a
  different `command` got a different hash). The list then showed
  `mash: Error: Connection failed`, because the registered program was a
  Linux build's path that does not exist on the Mac: a server that loads was
  not observed. An approval made from the home directory was honoured from
  one other folder that was not a repository; whether a repository needs
  its own is unknown. `mcp disable mash` writes `mcp-disabled.json` beside
  it. Those files are undocumented, so Mash does not read them:
  `mash init` runs `mcp enable mash` from the home directory after writing
  or replacing the entry, when `cursor-agent` is found, turns a failure
  into a note (`AgentOutcome::note`, also in `next`), and
  `mash status --installation` says how to approve on the entry's finding.
- **The bundle and the copy.** `mash init` writes `~/.mash/plugin/cursor`
  (`bundle::Kind::Cursor`): `.cursor-plugin/plugin.json` (from
  `plugins/mash/cursor`, with the plugin version), `hooks/hooks.json`, the
  hook scripts except `prompt_recall.py` and `record_capture.py`, and the
  skills renamed `mash-NAME`. `bundle::copy` then replaces
  `~/.cursor/plugins/local/mash` with it, marker last, whenever the copy is
  not current by the digest marker. The plugin has no `mcp.json`: signed
  out, a local plugin's server did not appear in `mcp list`, and the path of
  `mash` belongs in the user-level entry.
- **Hooks.** `hooks/hooks.json` is `{"version": 1, "hooks": {"sessionStart":
  [{"command", "timeout"}], "postToolUse": [{"command", "matcher": "Read",
  "timeout"}]}}`. Commands are relative (`sh ./hooks/python.sh
  ./hooks/session_start.py`): Cursor's documentation says plugin hooks run
  in the plugin's folder and shows relative commands; it documents
  `${CURSOR_PLUGIN_ROOT}` expansion for a plugin's MCP config only, and on
  Windows runs hooks through PowerShell, where that spelling is not a
  variable. `recall_common.from_cursor` recognises a payload by
  `cursor_version`, takes `conversation_id` as the session (every event has
  it; only `sessionStart` also has `session_id`), the first of
  `workspace_roots` as `cwd`, and the read file from `tool_input` under
  `file_path`, `path` or `target_file`, because the documentation does not
  name the field. The reply is `{"additional_context": TEXT}`, or `{}` with
  nothing to add. `beforeSubmitPrompt` cannot add context, so there is no
  prompt hook.
- **Citing its own session.** `cursor` is not in `session_citations`, so the
  hooks never tell Cursor to save by session ID.
- **Removal.** `Agent::remove_mcp` and `remove_plugin` are
  `Removal::ByMash`: `mash uninstall` deletes the entry and the folder
  itself (`uninstall/agents.rs`), and `undo` names them for doing it by
  hand.
- **Known overlap.** Cursor imports Claude Code's hooks and skills from
  `~/.claude` by default ("Include Third-Party Plugins, Skills, and Other
  Configs", Cursor Settings → Agents → Third-Party Imports), so someone with
  Mash's Claude Code plugin may get Mash's skills and recall twice. Nothing
  detects this; `docs/plugin.md` names the setting. Whether those imported
  hooks receive Cursor's payload shape is unknown.
- **Checked live (2026-11-29).** `cursor-agent` 2026.11.22 on macOS, signed
  in with `CURSOR_API_KEY`, `-p --trust --approve-mcps`, Mash 0.3.2: the
  agent listed all 13 `mash-` skills from `~/.cursor/plugins/local/mash`;
  `sessionStart` and `postToolUse` (`Read`) ran the scripts from the plugin's
  folder with `conversation_id`, `workspace_roots`, `tool_name: "Read"` and
  `tool_input.file_path` as assumed; `{}` is accepted as saying nothing; and
  the model quoted both the session recall and the file-read recall given as
  `additional_context`. Signed out, or with an invalid key, the CLI exits
  before loading anything.
- **Not done.** The Cursor editor was not checked (signed out it shows only
  its sign-in page). A project's `.cursor/mcp.json` override is not looked
  for. Memory backfill refuses Cursor. Windows is untested.

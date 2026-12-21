# mash development instructions

## Product scope

Read [PILLARS.md](PILLARS.md) first: what Mash is for. Every change should
serve at least one pillar; question work that serves none.

Mash is a Rust CLI with JSON output, a stdio MCP server, and a web dashboard.
One authenticated service uses PostgreSQL for history and Qdrant for search.

Remove superseded local/shared storage paths as their replacements are verified.
Use “Mash server”, “history database”, “search index” and machine filters in the
product. The dashboard is part of this migration, including setup and Insights.
Node and server configuration is strict TOML only. Do not add JSON compatibility or conversion.

- Keep connector discovery in the supervised process framework. Do not add
  in-process provider plugins, alternate output modes, or a TUI. Portable canonical export/import
  is supported; exclude deployment credentials, models and provider files.
  Clearly document that exports preserve sensitive canonical history.

- Unsafe Rust is forbidden except for the single Win32 call that configures
  Windows connector Job Objects in `mash-model`. Keep that call behind a safe
  interface and document its safety invariants.

## Find the applicable guide

When work touches a path from this table, read its guide before making changes.
From a repository-root session, open the relevant guides as you enter those areas.

| Area | Guide |
| --- | --- |
| `cli/`, CLI entry points | [Mash CLI](cli/AGENTS.md) |
| `dashboard/`, shared chart rendering | [Dashboard frontend](dashboard/AGENTS.md) |
| `crates/mash-dash/`, dashboard HTTP | [Dashboard server](crates/mash-dash/AGENTS.md) |
| `site/` | [Website](site/AGENTS.md) |
| `desktop/` | [Desktop](desktop/AGENTS.md) |
| `raycast/` | [Raycast](raycast/AGENTS.md) |
| `crates/mash-ingest/`, `connector-sdk/`, history connectors | [History readers](crates/mash-ingest/AGENTS.md) |
| `crates/mash-history/`, migrations and canonical data | [PostgreSQL history](crates/mash-history/AGENTS.md) |
| `crates/mash-server/`, HTTP/API, Insights, model gateway | [Mash service](crates/mash-server/AGENTS.md) |
| `crates/mash-search/`, Qdrant and models | [Search](crates/mash-search/AGENTS.md) |
| `crates/mash-mcp/`, MCP tools and front | [MCP](crates/mash-mcp/AGENTS.md) |
| `crates/mash-host/`, native service supervisor | [Native service](crates/mash-host/AGENTS.md) |
| `protocol/`, concurrency and retry contracts | [Protocol models](protocol/AGENTS.md) |
| `deployment/`, installers, releases | [Deployment](deployment/AGENTS.md) |
| `tools/`, CI, Python, test or build changes | [Development and verification](tools/AGENTS.md) |
| `docs/`, README and public docs | [Documentation](docs/AGENTS.md) |

The [workspace map](docs/internal/development.md) also covers `app/` and
the shared crates. For cross-boundary changes, read the guides for each
affected boundary.

## Codebase discovery

Codebase Memory MCP is configured for this project in `.codex/config.toml`
and `.mcp.json`. Prefer its graph tools for structural code discovery:
`search_graph`, `trace_path`, `get_code_snippet`, and `get_architecture`.
At session start, confirm the `mash` project and current generation with
`list_projects` or `index_status`. Use task-directed verification and check
`check_index_coverage` for every evidence path before relying on graph results.
Read the reported source ranges when coverage is partial, stale, or unknown.
Use ordinary source searches for literals/configuration or when MCP is unavailable.
Refresh the graph after material source changes with `index_repository`.

## Implementation style

Prefer concrete functions and structs. External input returns typed JSON errors
and never panics. Await shared HTTP I/O and model-work boundaries. Keep Rusqlite,
parsing, and local inference on blocking workers; bound model work and serialize
MCP mutations while permitting read concurrency. Add a dependency only when it
is smaller and clearer than a local implementation of the required behavior.
Keep handwritten production files within 500 lines (`tools/check_file_lines.py`;
the files in its baseline may only shrink) and suppress long-function lints with
`#[expect]`, never `#[allow]`. Treat 450 lines as the point to reorganize, not
the limit as a target: a file that grows to 450 or more needs a growth review in
`tools/file-reviews/` (`--review-template PATH` starts one), so split it instead
along a real responsibility, into parts near half the limit, and write a review
only for a file that is one cohesive responsibility and would read worse split.
Never trim a file just under a threshold. The check's headroom line shows how
much room a change spent. Drive user services through `crates/mash-host/src/service.rs` and
put file, path and process plumbing in `mash-model`'s `platform` module.

Use typed Rust models for known serialized schemas throughout the application.
Use enums for providers, roles, phases, states, modes, and other known alternatives;
preserve unknown variants when external vocabularies are extensible. Keep generic
JSON limited to opaque provider tool payloads and SDK boundaries requiring it.

Use `apply_patch` for source edits. Preserve unrelated worktree changes. Do not
create compatibility copies or versioned replacement files.

## Git

`main` is the repository's only long-lived branch, and it is always green.
Work happens on short-lived `work/<name>` branches in their own worktrees and
lands on `main` through a pull request in GitHub's merge queue, which moves
`main` only to a commit the required checks passed on. Never push to `main`
directly; see Working in parallel.

## Working in parallel

Give every task or agent session its own worktree and short-lived branch:
`tools/worktree.sh new NAME` creates `../mash-worktrees/NAME` on `work/NAME`
from a fresh `origin/main` and prints its path. Work, commit and validate
there. Never edit the main checkout while another session is active: sessions
sharing one checkout stage each other's hunks, and a deploy or release run
from it picks up half-done files. `main` stays the only long-lived branch.

Before calling an implementation task complete, land the validated changes and
verify that `origin/main` contains them. Keep work on a branch or in draft when
James asks for that.

Use `tools/worktree.sh land NAME --wait` to land. It rebases onto
`origin/main` (a conflict only in generated contract files is resolved, and
each generated file both sides changed is regenerated and committed; see
`tools/generate-contracts.sh`), runs `tools/pre-push.sh`, pushes the branch, opens its pull
request and puts it in the merge queue, then follows it until `main` has the
change. The queue runs the required checks on your commits rebased onto `main`
and whatever is queued ahead, which takes about twenty minutes for a Rust
change and two for one that touches only instructions. If it rejects the
change, `land` exits non-zero and names the failed checks with their
addresses; `main` is untouched. Fix the cause, commit and land again. Do not
push to `main` yourself, and do not use `land --direct`, which is an
administrator's way past the queue for an emergency James has named. Then
`tools/worktree.sh done NAME` removes the worktree and its merged branch. Deploy
and release only from the `_deploy` tree (`tools/worktree.sh deploy-tree`, a
detached checkout of `origin/main`) or another clean checkout at `origin/main`,
running `bash tools/fleet.sh` inside it.

Run `tools/install-hooks.sh` once per clone. Its pre-push hook runs the quick
checks CI would fail on, for the files the push changes, in a few seconds.
`git push --no-verify` skips it and is for emergencies only. The full procedure
is in `docs/internal/development.md`.

## Verification

Use the development and verification guide above for focused checks, platform
fixtures and release gates. Follow the protocol guide when changing a modeled
protocol and the deployment guide when preparing a release.

## Agent work tracking


Use Beads (`bd`) for substantive work and discovered follow-ups. Its Dolt history
lives in the private `mashhq/mash-beads` repository, never in this one. On a fresh
clone, run `bd config set sync.remote git+https://github.com/mashhq/mash-beads.git`
and `bd bootstrap`; then run `bd prime` for the workflow and `bd ready` for available
tasks. Create focused issues, claim work with `bd update ID --status in_progress`,
record dependencies with `bd dep add`, and close issues only after validation.
Preserve existing issues. Beads uses a separate Dolt database; do not commit its
runtime files or credentials. Before finishing work, run `bd dolt commit` and
`bd dolt push` as well as committing and pushing the implementation.

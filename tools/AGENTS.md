# Development and verification

Read the root guide first. Use this guide for build tooling, CI, test environments and verification. Release and fleet commands also follow the [deployment guide](../deployment/AGENTS.md).

## Python conventions

Use `.agents/skills/python-coding-conventions/SKILL.md` when changing Python.
The same skill is linked under `.claude/skills` and `.codex/skills`.
Run Python through `uv`; use Ruff and `ty` for the affected modules and run
the full Python test suite before completing Python changes.

Dependency-free CI fixtures take precedence over library defaults in the skill. Keep existing stdlib
`argparse`/`json` entry points and canonical codecs where replacing them would
change pinned bytes, historical reproduction, or the dependency-free execution
contract. New validated records should be typed; new standalone tooling may use
Click, Pydantic and orjson when its environment explicitly provides them.

New research experiments use Optuna for registered trial selection/records and
MLflow for experiment tracking. Keep metadata in local SQLite and artifacts
under the private research directory; log parameters, provenance hashes and
aggregate results. Do not autolog or upload raw chat text, annotations, embeddings
or per-chat predictions to MLflow. Preserve frozen baselines and keep new
candidates separate. Do not rewrite historical studies just to add tracking.

## Verification

Tasks run through `just`: `just` alone lists every recipe by group (develop,
test, quality, deploy, release, design), and the recipes call the scripts in
`tools/` and the packages' own scripts. Add a task to the `justfile`.
Install just with `bash tools/install-just.sh`; see "Task runner" in
`docs/internal/development.md`.

### Implementation checks

Use Proptest for agent-history invariants across varied inputs or operation
sequences, with an independent expected state. Generated retries, rejections,
reopenings and archive round trips supplement named regressions.
Keep cases bounded in normal CI, reproduce failures with `PROPTEST_RNG_SEED`,
and promote shrunk failures to focused deterministic regressions. Property
tests do not replace public API or disposable backend tests.
Keep shrunk failures as named regressions. Run backend sequence tests against
disposable Qdrant services with explicit resource limits.

Use `just mutation-tools` then `just mutation-check` for focused test-quality
audits when changing critical validation/freshness guards or strengthening their
tests. Scope lives in `.cargo/mutants.toml`; keep the selected tests aligned with
the selected source. Inspect surviving mutants for missing assertions, invalid
test selection or equivalent behavior. Do not weaken production checks or add
blanket exclusions to obtain a score. Unviable mutants and timeouts are not
evidence that a test detected faulty behavior. Keep these audits manual rather
than adding them to every development iteration; see `docs/internal/verification.md`.

For failure ordering, prefer small per-instance test-only hooks at actual
durable boundaries. Assert persisted state and recovery after interruption;
distinguish simulated failures from process termination and power loss.

Use `just iterate 'test(changed_behavior)'` for the normal development loop:
formatting, Clippy, then explicitly selected nextest regressions. A missing or
empty selection fails; this mode never certifies full acceptance or builds an
optimized release. Preserve passing evidence until relevant inputs change.
Focused checks and relevant tooling fixtures are enough to commit and push.
After a rebase, re-run formatting, workspace Clippy and the tests touching the
files the rebase changed that the branch changes too (`tools/worktree.sh land`
prints them); leave the broad suites to the merge queue, which runs them on
the rebased commits. See "What an iteration runs" in `docs/internal/verification.md`.

`just iterate` is the fast path; use it instead of raw Cargo commands. It keeps
the warm incremental cache (the machine-wide Cargo configuration on Xenia turns
incremental compilation off and adds a compiler cache wrapper, which makes a
raw `cargo build-clif` after a one-line edit recompile the whole crate, about
90 seconds instead of 25). After the formatting check it runs Clippy and the
tests at the same time, as two `agent-test` jobs, and reports both; do not wrap
it in `agent-test` yourself. It builds and runs the unit tests of one crate: `mash-app` by default, or the
one `--package` names (`--package mash-dash`, `mash-ingest`, `mash-model`, `mash`,
or `all`). Name the crate the change and its tests are in: a dashboard edit
with `--package mash-dash` takes about 9 seconds and no crate more than about 21, and a filter that matches no
test in the chosen crate fails. Add `--targets all`,
or name a binary in the filter such as `binary(cli_contract)`, when the change
touches the CLI contract or another integration target; do so for public CLI/MCP
boundary changes. Use `just dev-build` for a debug `mash` to try by hand; it
prints the binary's path. A dashboard-only change needs no Rust build: run
`pnpm dev` in `dashboard/` against a running `mash dash` (see
`dashboard/README.md`). Measurements and the reasons are in
`docs/internal/development.md`.

Run `just validate-dev` once for a stable release batch, after focused checks
pass. It runs the broader gates without building a release binary. The release
runner reuses a receipt for identical source, toolchain and effective validation
inputs across commits; commit identity and `MASH_BUILD_REVISION` affect binary
stamping, not validation reuse. Never reuse a binary stamped for another release.
Do not repeat broad gates after every edit or push. Formatting and Clippy precede
expensive fixtures and broad tests, so cheap failures stop early.

Keep project logs, downloads, research captures and other durable work artifacts
under `/home/james/scratch/mash-artifacts`, outside Git. Do not use `/tmp/mash*`
for these artifacts. Earlier temporary artifacts were moved to
`/home/james/scratch/mash-artifacts/tmp-migration-2026-09-30`.
Use the persistent target and test temporary directories below for validation.

Each checkout has its own persistent Xenia target directory, which
`tools/target-dir.sh` prints: the main checkout's is
`/home/james/scratch/achi-targets/integrated`, a worktree's
`/home/james/scratch/achi-targets/NAME`. `just` recipes and `tools/pre-push.sh`
use it by default. Never point a worktree at another checkout's target: a
shared one served one worktree's compiled crates to another.
`tools/worktree.sh done NAME` removes the worktree's target and
`tools/worktree.sh targets --prune` removes any no worktree uses.

Use the persistent Xenia target and temp directories:
The raw broad commands below belong to release milestones; use the canonical
focused runner during ordinary implementation.

```bash
env TMPDIR=/home/james/scratch/achi-tmp \
  CARGO_TARGET_DIR="$(tools/target-dir.sh)" \
  CARGO_INCREMENTAL=0 cargo test-clif

env TMPDIR=/home/james/scratch/achi-tmp \
  CARGO_TARGET_DIR="$(tools/target-dir.sh)" \
  CARGO_INCREMENTAL=0 cargo clippy --all-targets -- -D warnings

cargo fmt --check

env TMPDIR=/home/james/scratch/achi-tmp \
  CARGO_TARGET_DIR="$(tools/target-dir.sh)" \
  CARGO_INCREMENTAL=0 cargo test --doc
```

The real-model integration test is ignored by default and requires an explicit
`MASH_TEST_MODELS_DIR` pointing at assets created by `mash models install`.
Keep full shared-backend validation on disposable services separate from
real-corpus benchmarks and bulk collection cleanup. Large Qdrant collection
deletion can delay unrelated requests and make short integration-test deadlines
fail. Give benchmarks their own backend instance and clean up only their owned
groups/collections after their process handles have completed.
The ignored `shared_backend_persisted_restart_contract` owns and restarts fresh
Qdrant containers, plus real API processes. Preload the
same image used by CI and set `MASH_TEST_SERVER_BINARY` to the built mash-server binary;
set `MASH_TEST_DOCKER_SG=1` on Xenia for Docker group access. It rediscovers host
ports after database restarts and never restarts the externally supplied test
services. CI also removes fixtures with its exact run-owner label if the test
fails or times out. This verifies acknowledged writes after graceful database
restart and SIGKILL process termination using the same persisted host storage,
not power-loss durability or failover.

Use `cargo build-clif`, `cargo run-clif`, and `cargo test-clif` for directed
diagnosis only, always with `CARGO_INCREMENTAL=1 RUSTC_WRAPPER=` and the
persistent target directory; use `just iterate` and `just dev-build` for
iteration. Keep formatting and Clippy
in that loop, and doctests at release milestones. On the installed
August 2026 nightly, Clippy needs `RUSTFLAGS=-Znext-solver=no` to avoid its known
async-code compiler crash.

The workspace is `mash` (the root package: the two executables' entry points, `build.rs` with the commit stamp, and the CLI contract tests in `cli/tests/`; keep it that thin, because every commit recompiles it), `mash-cli` (the `mash` command line, in `cli/`; `mash-server`'s process arguments are in `crates/mash-server/src/cli.rs`, so `mash` never links the service), `mash-app` (the application library, in `app/`) and the crates under `crates/` (`mash-query`, `mash-fleet`, `mash-model`, `mash-ingest`, `mash-storage`, `mash-search`, `mash-protocol`, `mash-history`, `mash-llm`, `mash-host`, `mash-mcp`, `mash-server`, `mash-dash`, and the test-only `mash-integration`). Each crate's files are under its own directory; `app/` holds only `mash-app`. `mash-protocol` is what clients and the service share (wire types, the service client, the upload queue, the analytics query language); `mash-history` is the service's PostgreSQL store, and only `mash-server` (and tests above it) may depend on it: `mash-app` and every client crate reach history through `mash-protocol` and never build SQLx. `mash-server` never depends on `mash-app`. Tests that index or search through `mash-app`'s core against a real service live in `mash-integration` (`crates/mash-integration/src/`), above both `mash-app` and `mash-server`, so `mash-app` has no `mash-server` dependency, not even for tests; the store's Qdrant tests in `crates/mash-history/src/qdrant/tests/`; canonical PostgreSQL tests in `crates/mash-history/src/history/`; see the crate table in `docs/internal/development.md`. A lower crate never refers to a higher one, and a new workspace crate must be added to the Cranelift aliases in `.cargo/config.toml`. Query-only iteration can use
`env CARGO_INCREMENTAL=1 RUSTC_WRAPPER= cargo test-clif -p mash-query`.
See [docs/crate-boundaries.md](https://github.com/mashhq/mash/blob/a49210157b990b23c5ef9f90d5d1d13fd3ce9f11/docs/crate-boundaries.md); integrated search validation remains required
when changing query behavior.

For repeated unit-test edits, use the persistent target/temp directories above
with `CARGO_INCREMENTAL=1 RUSTC_WRAPPER= cargo test-clif --lib`, adding a focused
`-E` expression when appropriate. Warm incremental builds substantially reduce
small test-edit rebuild time on Xenia; the initial build is slower and uses more
disk cache. Bypass the local wrapper for this path because its incremental build
failed. Include public CLI/MCP or retrieval/publication boundary regressions in
the focused selection when changing those paths. Run broader CLI/MCP, real-model
and shared-backend acceptance at a release milestone when those paths are affected.
Do not treat a unit-only run as evidence for integration behavior or full acceptance.

## Visual verification

The main pages of the dashboard and the site, and every Storybook story, are
compared with committed pictures (`bash tools/visual.sh`; see "Visual
baselines" in `docs/internal/verification.md`). A deliberate visual change must update the
baselines in the same change (`bash tools/visual.sh all --update`, then review
the pictures). Never update baselines to silence a difference you cannot
explain.

Keep linked preview servers available while the user reviews them. Build and
validate a replacement on a separate endpoint before sharing it; do not stop an
in-use preview as part of a test or rebuild. Record the preview PID, address,
startup time and log location under mash-artifacts. For reported browser failures,
correlate the recording's time with preview process lifecycles before assuming a
routing defect, and test the affected browser engine when available.

## Preview worktrees

For work on the dashboard or the website, start a live preview with
`tools/worktree.sh preview NAME` (`--site` for the website) and give James the
address it prints, so he can watch the change from his phone; stop it with
`--stop` when the work is done. It shows made-up demo history. Never pass
`--real`, which shows real chat history to the whole tailnet, unless he asks.

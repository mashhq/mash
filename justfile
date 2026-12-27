# Mash's tasks. `just` lists them by group; `just --show RECIPE` prints one.
#
# The recipes call the scripts in tools/ and the packages' own scripts, which
# hold the logic; this file only names them and carries the settings below.
# Install the pinned `just` with `bash tools/install-just.sh` (Linux), or see
# "Task runner" in docs/internal/development.md for macOS and Windows.
#
# Settings. Each takes its value from the environment and can also be given
# before the recipe, so these two are the same:
#
#   DEV_TARGET_DIR=/somewhere just dev-build
#   just DEV_TARGET_DIR=/somewhere dev-build
#
#   DEV_TMPDIR       TMPDIR for Rust builds and tests. The default is Xenia's
#                    disk-backed scratch directory.
#   DEV_TARGET_DIR   the Cargo target directory `iterate`, `dev-build`, `test`,
#                    `clippy` and `validate-dev` share. Each checkout has its
#                    own (tools/target-dir.sh): the main checkout's is
#                    achi-targets/integrated, a worktree's achi-targets/NAME.
#   DEV_RUN          a launcher put in front of heavy work: `agent-test` where
#                    it is installed (Xenia), nothing elsewhere. `DEV_RUN=`
#                    turns it off, as CI does.
#   CARGO_ARGS       extra Cargo arguments for `build`, `dev-build`, `coverage`.
#   COVERAGE_OUTPUT  where `coverage` writes its JSON report.
#   FOCUS, PACKAGE, TARGETS   `iterate`'s filter, crate and `all`; also its arguments.
#   OWNER            the one test run `test-cleanup` removes containers for.

set minimum-version := '1.55.0'
set shell := ["bash", "-euo", "pipefail", "-c"]

DEV_TMPDIR := env('DEV_TMPDIR', '/home/james/scratch/achi-tmp')
DEV_TARGET_DIR := env('DEV_TARGET_DIR', shell('bash "$1"', justfile_directory() / 'tools' / 'target-dir.sh'))
agent_test := '/home/james/.local/bin/agent-test'
DEV_RUN := env('DEV_RUN', if path_exists(agent_test) == 'true' { agent_test } else { '' })
CARGO_ARGS := env('CARGO_ARGS', '')
COVERAGE_OUTPUT := env('COVERAGE_OUTPUT', 'target/llvm-cov/coverage.json')
FOCUS := env('FOCUS', '')
PACKAGE := env('PACKAGE', '')
TARGETS := env('TARGETS', 'lib')
OWNER := env('OWNER', '')

# mold where it is installed, for `dev-build`, `test` and `clippy`: the same
# linker as `iterate`, so they share one warm cache.
dev_linker := if shell('command -v mold 2>/dev/null || true') != '' { 'CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=mold"' } else { '' }
dev_dirs := 'TMPDIR="' + DEV_TMPDIR + '" CARGO_TARGET_DIR="' + DEV_TARGET_DIR + '"'
just := quote(just_executable()) + ' --justfile ' + quote(justfile())

[private]
default:
    @{{ just }} --list --unsorted

# ---- develop ----------------------------------------------------------------

# The edit loop: rustfmt, Clippy and the tests FOCUS selects (--package CRATE, --targets all)
[arg('package', long)]
[arg('targets', long)]
[group('develop')]
iterate $focus=FOCUS package=PACKAGE targets=TARGETS:
    @test -n "${focus}" || { echo "Name a nextest filter for the changed behavior: just iterate 'test(changed_behavior)' (or set FOCUS)"; exit 2; }
    env {{ dev_dirs }} CARGO_INCREMENTAL=1 RUSTC_WRAPPER= MASH_ITERATE_LAUNCHER="{{ DEV_RUN }}" MASH_ITERATE_PACKAGE="{{ package }}" bash tools/build-dev-linux.sh --focused "${focus}" {{ if targets == 'all' { '--all-targets' } else { '' } }}

# A debug `mash` to try by hand; prints the binary's path
[group('develop')]
dev-build *cargo_args=CARGO_ARGS:
    {{ DEV_RUN }} env {{ dev_dirs }} CARGO_INCREMENTAL=1 RUSTC_WRAPPER= {{ dev_linker }} cargo build-clif --locked --bin mash {{ cargo_args }}
    bash tools/stage-connector-readers.sh --profile "{{ DEV_TARGET_DIR }}/debug"
    @echo "{{ DEV_TARGET_DIR }}/debug/mash"

# The broader gates for a stable release batch, without building a release binary
[group('develop')]
validate-dev:
    {{ DEV_RUN }} env {{ dev_dirs }} CARGO_INCREMENTAL=0 bash tools/build-dev-linux.sh --validate-only

# Check the history skill, then build the workspace
[group('develop')]
build *cargo_args=CARGO_ARGS: check-skills
    cargo build-clif {{ cargo_args }}

# The documentation site's dev server
[group('develop')]
[positional-arguments]
site-dev *args:
    pnpm --dir site dev "$@"

# The site with the Agentation review toolbar, to annotate pages for an agent
[group('develop')]
site-review:
    pnpm --dir site dev:review

# A worktree on branch work/NAME for one task: NAME [BASE] [--deps site,raycast]
[group('develop')]
[positional-arguments]
worktree-new name *args:
    bash tools/worktree.sh new "$@"

# Land a worktree's commits on main through the merge queue, and wait for them
[group('develop')]
[positional-arguments]
worktree-land name *flags='--wait':
    bash tools/worktree.sh land "$@"

# Remove a landed worktree and its branch (--force discards unlanded work)
[group('develop')]
[positional-arguments]
worktree-done name *flags:
    bash tools/worktree.sh done "$@"

# Every worktree of this clone
[group('develop')]
worktree-list:
    bash tools/worktree.sh list

# A worktree's dev server on the tailnet: NAME [--site|--storybook] [--local] [--stop]
[group('develop')]
[positional-arguments]
worktree-preview name *flags:
    bash tools/worktree.sh preview "$@"

# The previews that are recorded, and whether each answers
[group('develop')]
worktree-previews:
    bash tools/worktree.sh previews

# ---- test -------------------------------------------------------------------

# One crate's Rust tests from the warm cache: CRATE [NEXTEST ARGUMENTS]
[group('test')]
[positional-arguments]
test crate='mash-app' *nextest_args:
    if [[ "$1" == mash || "$1" == mash-integration ]]; then {{ DEV_RUN }} env {{ dev_dirs }} CARGO_INCREMENTAL=1 RUSTC_WRAPPER= {{ dev_linker }} cargo build-clif --locked && bash tools/stage-connector-readers.sh --profile "{{ DEV_TARGET_DIR }}/debug"; fi
    {{ DEV_RUN }} env {{ dev_dirs }} CARGO_INCREMENTAL=1 RUSTC_WRAPPER= {{ dev_linker }} cargo test-clif --locked -p "$1" "${@:2}"

# Run one ingest connector module's tests (the connector seams' scoped verify;
# the shared native/fold tests stay with the crate-wide verify on the core seam)
[group('test')]
test-connector-claude-code: (_connector-tests "test(claude)")

# The Codex rollout connector's tests
[group('test')]
test-connector-codex: (_connector-tests "test(codex) and not test(codex_store)")

# The Codex paginated-store connector's tests
[group('test')]
test-connector-codex-store: (_connector-tests "test(codex_store)")

# The Copilot connectors' tests
[group('test')]
test-connector-copilot: (_connector-tests "test(copilot)")

# The Cursor and GROK connector family's tests
[group('test')]
test-connector-cursor-grok: (_connector-tests "test(cursor)")

# The Antigravity connector's tests
[group('test')]
test-connector-antigravity: (_connector-tests "test(antigravity)")

# The OpenCode connector's tests
[group('test')]
test-connector-opencode: (_connector-tests "test(opencode)")

# The legacy inbox connector's tests
[group('test')]
test-connector-interchange: (_connector-tests "test(interchange)")

[private]
_connector-tests filter:
    {{ DEV_RUN }} env {{ dev_dirs }} CARGO_INCREMENTAL=1 RUSTC_WRAPPER= {{ dev_linker }} cargo test-clif --locked -p mash-ingest -E '{{ filter }}'

# Exercise fleet checks and explicit refresh against a disposable service
[group('test')]
[positional-arguments]
fleet-probe-check binary:
    {{ DEV_RUN }} env {{ dev_dirs }} CARGO_INCREMENTAL=1 RUSTC_WRAPPER= {{ dev_linker }} uv run --no-project python .github/scripts/fleet-probe-smoke.py "$1" cargo test-clif --locked -p mash-fleet --profile ci --run-ignored only --no-tests fail -E 'test(probe_checks_without_ingestion_and_refreshes_only_when_requested)'

# Documentation content, site types, rendering tests and production output
[group('test')]
docs-check:
    pnpm --dir site lint
    pnpm --dir site knip
    {{ DEV_RUN }} pnpm --dir site check
    {{ DEV_RUN }} pnpm --dir site test
    {{ DEV_RUN }} pnpm --dir site build

# Production HTTP contracts against an explicitly configured disposable backend
[group('test')]
test-service:
    {{ just }} test mash-server --test service_contract --run-ignored ignored-only

# The MCP tools' hermetic lane verify: per-tool wire contract fixtures plus
# every mash-mcp test that needs no deploy stack, no external network and
# no disposable services (the pre-existing lib suite's fakes are loopback
# only). The connector staging runs with uv offline enforcement, so a cold
# cache fails loudly instead of fetching; Cargo runs --locked against the
# warm registry cache like every other recipe. ort-sys is the one build
# input that would download on a cold cache, and it cannot be switched
# off by variable (its build script treats CARGO_NET_OFFLINE, ORT_OFFLINE
# and ORT_SKIP_DOWNLOAD alike as 'defer to a link error'), so the recipe
# guards the cache instead, naming the exact distribution ort-sys
# resolves for this target under the locked ort-sys (2.0.0-rc.15, the
# workspace's feature set): no cached binary for that distribution, no
# run. ORT_CACHE_DIR and XDG_CACHE_HOME are pinned to the guarded root
# for the whole run, so the build script cannot resolve a different
# cache. A cargo-tree offline preflight proves every locked package is
# already in the local registry cache (resolved workspace-wide with
# the same --all-features selection nextest uses) before anything
# builds. The
# effective build target must be the guarded target: ort-sys keys its
# cache by target, so a CARGO_BUILD_TARGET or config build.target
# naming anything else fails the run rather than reaching for another
# target's distribution. A Cargo [env] entry forcing ORT_CACHE_DIR or
# XDG_CACHE_HOME away from the guarded root likewise fails the run:
# Cargo would apply it to the build script over this recipe's own pin.
# The run also pins NO_PROXY/no_proxy to loopback: the fixtures' wire
# subprocess inherits the caller's proxy settings, and the shared HTTP
# client honors system proxies — without the exemption a caller's
# HTTP_PROXY could route a loopback fixture request off the machine.
# A lockfile bump that changes ort-sys or the distribution makes the
# guard fail loudly until it is updated — the safe direction. The run also pins
# ORT_LIB_PATH to the guarded distribution: with it set, ort-sys's
# build script takes its user-provided branch and returns before the
# download branch, so the download is unreachable during the run
# rather than merely unlikely - a distribution that vanishes mid-run
# fails the link, loudly. The run line also re-exports the resolved
# target in its trimmed form: Cargo's resolver trims a padded
# CARGO_BUILD_TARGET, but rustc's triple parser does not, so the
# value is normalized before the build sees it. CARGO_NET_OFFLINE=true covers the run's own
# Cargo invocations the same way (the preflight alone would leave a
# time-of-check gap): with ORT_LIB_PATH pinned, ort-sys returns before
# the offline check that otherwise defers to a link error, so the
# variable is safe here.
# Service-level tests are #[ignore]d out of this run; they belong to
# test-mcp-service, never to this one.
[group('test')]
test-mcp-hermetic:
    @host=$(rustc -vV | sed -n 's/^host: //p'); [ "$host" = "x86_64-unknown-linux-gnu" ] || { echo "This verify guards only the x86_64-unknown-linux-gnu ONNX Runtime distribution; the host is $host — it does not fetch"; exit 1; }; targets=$(python3 tools/stage-readers-for-build.py --targets); [ -z "$targets" ] || [ "$targets" = "$host" ] || { echo "The effective build targets are: $targets; this verify guards only $host — it does not fetch another target's ONNX Runtime distribution"; exit 1; }
    @envcfg=$(cargo -Z unstable-options config get env 2>/dev/null || true); for v in ORT_CACHE_DIR XDG_CACHE_HOME NO_PROXY no_proxy ORT_LIB_PATH ORT_LIB_LOCATION; do if printf '%s' "$envcfg" | grep -q "^env\.$v\.relative = true"; then echo "Cargo config sets $v with relative = true, which resolves it as a path — this verify does not fetch"; exit 1; fi; if printf '%s' "$envcfg" | grep -q "^env\.$v\.force = true"; then val=$(printf '%s' "$envcfg" | grep "^env\.$v\.value" | sed 's/^[^=]*= *//; s/^"//; s/"$//'); case "$v:$val" in "ORT_CACHE_DIR:$HOME/.cache/ort.pyke.io"|"XDG_CACHE_HOME:$HOME/.cache"|"NO_PROXY:127.0.0.1,localhost"|"no_proxy:127.0.0.1,localhost"|"ORT_LIB_PATH:$HOME/.cache/ort.pyke.io/dfbin/x86_64-unknown-linux-gnu/02aac0d3b4927026292088986d7a377c657c88761b1c068be217a67b35447678"|"ORT_LIB_LOCATION:$HOME/.cache/ort.pyke.io/dfbin/x86_64-unknown-linux-gnu/02aac0d3b4927026292088986d7a377c657c88761b1c068be217a67b35447678") ;; *) echo "Cargo config forces $v to $val, away from the guarded value — this verify does not fetch"; exit 1;; esac; fi; done
    @grep -A1 '^name = "ort-sys"' Cargo.lock | grep -q '^version = "2.0.0-rc.15"$' || { echo 'Cargo.lock no longer pins ort-sys 2.0.0-rc.15; re-resolve the guarded ONNX Runtime distribution — this verify does not fetch'; exit 1; }
    @ls "$HOME/.cache/ort.pyke.io/dfbin/x86_64-unknown-linux-gnu/02aac0d3b4927026292088986d7a377c657c88761b1c068be217a67b35447678/libonnxruntime.a" >/dev/null 2>&1 || { echo 'The ONNX Runtime binary cache is cold; warm it with a normal build first — this verify does not fetch'; exit 1; }
    @cargo metadata --offline --locked --all-features --format-version 1 >/dev/null 2>&1 || { echo 'Not every locked package is in the local Cargo cache; warm it with a normal build first — this verify does not fetch'; exit 1; }
    @UV_OFFLINE=1 python3 tools/stage-readers-for-build.py "{{ DEV_TARGET_DIR }}"
    @trimmed=$(python3 -c 'import os, sys; sys.stdout.write(os.environ.get("CARGO_BUILD_TARGET", "").strip())'); if [ -n "$trimmed" ]; then export CARGO_BUILD_TARGET="$trimmed"; else unset CARGO_BUILD_TARGET; fi; tgt=$(python3 tools/stage-readers-for-build.py --targets); if [ -n "$tgt" ]; then export CARGO_BUILD_TARGET="$tgt"; fi; ORT_CACHE_DIR="$HOME/.cache/ort.pyke.io" XDG_CACHE_HOME="$HOME/.cache" NO_PROXY="127.0.0.1,localhost" no_proxy="127.0.0.1,localhost" CARGO_NET_OFFLINE=true ORT_LIB_PATH="$HOME/.cache/ort.pyke.io/dfbin/x86_64-unknown-linux-gnu/02aac0d3b4927026292088986d7a377c657c88761b1c068be217a67b35447678" {{ just }} DEV_TARGET_DIR="{{ DEV_TARGET_DIR }}" test mash-mcp --no-tests fail

# The MCP tools' service-level verify: the #[ignore]d mash-mcp tests and the
# tool_contracts service trial, against disposable PostgreSQL and Qdrant in
# MASH_TEST_* (plus MASH_TEST_MODELS_DIR for the model tests). Standing home:
# every production join and every campaign landing touching S3, with the
# deploy stack up, owned by the serial track.
[group('test')]
test-mcp-service:
    @test -n "${MASH_TEST_POSTGRES_URL:-}" || { echo 'Set MASH_TEST_POSTGRES_URL to a disposable PostgreSQL'; exit 1; }
    @test -n "${MASH_TEST_QDRANT_URL:-}" || { echo 'Set MASH_TEST_QDRANT_URL to a disposable Qdrant'; exit 1; }
    @test -n "${MASH_TEST_QDRANT_GRPC_URL:-}" || { echo 'Set MASH_TEST_QDRANT_GRPC_URL to the same disposable Qdrant'; exit 1; }
    @test -n "${MASH_TEST_MODELS_DIR:-}" || { echo 'Set MASH_TEST_MODELS_DIR to explicitly installed test models'; exit 1; }
    @test -n "${MASH_TEST_ANALYTICS_POSTGRES_URL:-}" || { echo 'Set MASH_TEST_ANALYTICS_POSTGRES_URL to a disposable PostgreSQL analytics database'; exit 1; }
    @python3 tools/stage-readers-for-build.py "{{ DEV_TARGET_DIR }}"
    @trimmed=$(python3 -c 'import os, sys; sys.stdout.write(os.environ.get("CARGO_BUILD_TARGET", "").strip())'); if [ -n "$trimmed" ]; then export CARGO_BUILD_TARGET="$trimmed"; else unset CARGO_BUILD_TARGET; fi; {{ just }} DEV_TARGET_DIR="{{ DEV_TARGET_DIR }}" test mash-mcp --profile ci --run-ignored only --no-tests fail -j 1

# Compare pages with their committed pictures: [site] [--exact] [--no-build]
[group('test')]
[positional-arguments]
visual package='site' *args:
    bash tools/visual.sh "$@"

# Take the pictures again after a deliberate change: [site]
[group('test')]
[positional-arguments]
visual-update package='site' *args:
    bash tools/visual.sh "$1" --update "${@:2}"

# Hook checks; MASH_RECALL_TEST_BINARY enables the real-service regression
[group('test')]
hook-tests:
    cd plugins/mash/hooks && uv tool run --from ruff==0.15.20 ruff check .
    cd plugins/mash/hooks && uv tool run --from ruff==0.15.20 ruff format --check .
    cd plugins/mash/hooks && uv tool run --from ty==0.0.38 ty check .
    cd plugins/mash/hooks && {{ DEV_RUN }} env TMPDIR="{{ DEV_TMPDIR }}" uv run --no-project python -m unittest discover -s tests

# The tests of the scripts in tools/, or only those named (justfile, worktree, pre-push, ...)
[group('test')]
[positional-arguments]
tools-tests *names:
    #!/usr/bin/env bash
    set -euo pipefail
    export TMPDIR="${TMPDIR:-{{ DEV_TMPDIR }}}"
    if [[ $# -eq 0 ]]; then
        set -- justfile pre-push worktree dev-build dev-api pr-labels controller-environment run-ansible ansible release
        python3 -m unittest discover -s tools -p 'test_*.py'
    fi
    for name; do
        echo "== tools/test-$name.sh" >&2
        bash "tools/test-$name.sh"
    done

# The cheap checks CI would fail a push on: [BASE [HEAD]] or --worktree
[group('test')]
[positional-arguments]
pre-push *args:
    bash tools/pre-push.sh "$@"

# An LLVM coverage report over every test; needs models, a disposable Qdrant and its binaries
[group('test')]
coverage:
    @test -n "${MASH_TEST_MODELS_DIR:-}" || { echo 'Set MASH_TEST_MODELS_DIR to explicitly installed test models'; exit 1; }
    @test -n "${MASH_TEST_QDRANT_URL:-}" || { echo 'Set MASH_TEST_QDRANT_URL to disposable Qdrant 1.19+'; exit 1; }
    @test -n "${MASH_TEST_QDRANT_GRPC_URL:-}" || { echo 'Set MASH_TEST_QDRANT_GRPC_URL to the same disposable Qdrant instance'; exit 1; }
    @test -n "${MASH_TEST_SERVER_BINARY:-}" || { echo 'Set MASH_TEST_SERVER_BINARY to the coverage-target mash-server binary for database restart contracts'; exit 1; }
    @test -n "${MASH_TEST_CLI_BINARY:-}" || { echo 'Set MASH_TEST_CLI_BINARY to the coverage-target mash binary for MCP probe contracts'; exit 1; }
    cargo llvm-cov clean --workspace
    cargo llvm-cov nextest --no-report --run-ignored all -j 2 -E 'not test(benchmark)' {{ CARGO_ARGS }}
    cargo llvm-cov report --json --ignore-filename-regex '/generated/|/(tests|benchmarks)(/|\.rs$)|/test_support\.rs$|/semantic/evaluation(/|\.rs$)|/mash-integration/|/semantic/embeddings/cpu/sensitivity\.rs$|/storage/indexing/memory\.rs$' --output-path "{{ COVERAGE_OUTPUT }}"

# Remove containers tests left running (never a real Qdrant): [OWNER] for one run's
[group('test')]
test-cleanup owner=OWNER:
    bash tools/clean-test-containers.sh {{ owner }}

# Check scoped report results and optionally capture actual PostgreSQL plans
[group('test')]
verify-project-reports plans='':
    MASH_PROJECT_REPORT_PLANS={{ quote(plans) }} just test mash-server --features test-support --lib -E 'test(project_tools_volume)' --run-ignored ignored-only --success-output immediate

# ---- quality ----------------------------------------------------------------

# Formatting checks, frontend lints and new PostgreSQL migration checks
[group('quality')]
lint: lint-rust lint-site lint-raycast lint-migrations

# rustfmt's check for the workspace and the desktop app
[group('quality')]
lint-rust:
    cargo fmt --check
    cargo fmt --check --manifest-path desktop/src-tauri/Cargo.toml

# Squawk's PostgreSQL migration checks against the branch base or an explicit revision
[group('quality')]
lint-migrations base='':
    bash tools/lint-postgres-migrations.sh {{ quote(base) }}

# Biome's check of site/
[group('quality')]
lint-site:
    pnpm --dir site lint

# Raycast's lint: its manifest, Prettier and ESLint
[group('quality')]
lint-raycast:
    npm --prefix raycast run lint

# Clippy over the whole workspace with warnings as errors
[group('quality')]
[positional-arguments]
clippy *args='--all-targets':
    {{ DEV_RUN }} env {{ dev_dirs }} CARGO_INCREMENTAL=0 cargo clippy "$@" -- -D warnings

# Rewrite formatting: rustfmt for the workspace and the desktop app
[group('quality')]
fmt:
    cargo fmt
    cargo fmt --manifest-path desktop/src-tauri/Cargo.toml

# Type checks: Astro and tsc in site/
[group('quality')]
typecheck:
    pnpm --dir site check

# The dependency policy in deny.toml: advisories, licences, bans and sources
[group('quality')]
deny:
    cargo deny check

# Unused files, exports, types and dependencies in site/ and raycast/
[group('quality')]
knip:
    pnpm --dir site knip
    npm --prefix raycast run knip

# Keep the global stylesheets from growing (--update after removing CSS)
[group('quality')]
[positional-arguments]
css-budget *args:
    python3 tools/check_css_budget.py "$@"

# Keep source files within the line limit (--against BASE reviews growth too)
[group('quality')]
[positional-arguments]
file-lines *args:
    python3 tools/check_file_lines.py "$@"

# Verify that the root agent guide links every scoped guide exactly once
[group('quality')]
agent-guides:
    python3 tools/check_agent_guides.py

# Validate the crate map and architecture boundaries, or refresh the map with --write
[group('quality')]
[positional-arguments]
architecture-check *args:
    python3 tools/check_architecture.py "$@"

# Check seams.yaml covers every tracked path exactly once, or validate a lane set with --lanes FILE
[group('quality')]
[positional-arguments]
seams-check *args:
    python3 tools/check_seams.py "$@"

# Run the structural checks from one place (tools/checks): the full set, or a scoped subset with --changed [--against REV] / --files-from FILE
[group('quality')]
[positional-arguments]
checks *args:
    python3 -B tools/checks/run.py "$@"

# Discover upstream reader releases, capture a CLI session, or replay a synthetic fixture
[group('test')]
[positional-arguments]
connector-canary *args:
    uv run --no-project python tools/connector_canary.py "$@"

# Check the Python pipe SDK and its compatibility with legacy history records
[group('test')]
connector-sdk-check:
    uv sync --project connector-sdk --locked
    uv run --project connector-sdk ruff check connector-sdk
    uv run --project connector-sdk ruff format --check connector-sdk
    uv run --project connector-sdk ty check connector-sdk --exclude connector-sdk/examples/hermes_engineer
    {{ DEV_RUN }} uv run --project connector-sdk python -m pytest connector-sdk/tests

# Run one connector family's Tier A parity suite (the Rust baseline reader
# against the Python connector over the staged stores)
[group('test')]
parity-claude: (_parity "claude")

# Tier A parity for the Codex rollout connector
[group('test')]
parity-codex-rollouts: (_parity "codex-rollouts")

# Tier A parity for the Codex paginated-store connector
[group('test')]
parity-codex-store: (_parity "codex-store")

# Tier A parity for the Copilot CLI connector
[group('test')]
parity-copilot-cli: (_parity "copilot-cli")

# Tier A parity for the Copilot Chat connector
[group('test')]
parity-copilot-chat: (_parity "copilot-chat")

# Tier A parity for the OpenCode connector
[group('test')]
parity-opencode: (_parity "opencode")

# Tier A parity for the Antigravity connector
[group('test')]
parity-antigravity: (_parity "antigravity")

# Tier A parity for the GROK family's Cursor-era layouts
[group('test')]
parity-grok: (_parity "grok")

# Tier A parity for the GROK Build store layout
[group('test')]
parity-grok-build: (_parity "grok-build")

[private]
_parity connector:
    cd connector-sdk && uv run python -m parity.run --connector {{ connector }}

# Check the separately installed Hermes Engineer example and its live-WAL reader.
[group('test')]
hermes-connector-check:
    uv sync --project connector-sdk/examples/hermes_engineer --locked
    uv run --project connector-sdk/examples/hermes_engineer ruff check connector-sdk/examples/hermes_engineer
    uv run --project connector-sdk/examples/hermes_engineer ruff format --check connector-sdk/examples/hermes_engineer
    uv run --project connector-sdk/examples/hermes_engineer ty check connector-sdk/examples/hermes_engineer
    {{ DEV_RUN }} uv run --project connector-sdk/examples/hermes_engineer python -m pytest connector-sdk/examples/hermes_engineer/tests

# Check the converter that turns a Mash 0.3 index into an importable archive
[group('test')]
legacy-index-check:
    uv sync --project tools/legacy-index --frozen
    uv run --project tools/legacy-index ruff check tools/legacy-index
    uv run --project tools/legacy-index ruff format --check tools/legacy-index
    uv run --project tools/legacy-index ty check tools/legacy-index
    uv run --project tools/legacy-index pytest tools/legacy-index/tests

# Install the pinned TLA+ checker for `protocol-check`
[group('quality')]
protocol-tools:
    bash protocol/check.sh --install-tools

# The native service end to end in a throwaway home, with the real programs:
# builds `mash` and `mash-server`, then starts, indexes made-up chats,
# searches, kills and restarts, uses built-in Insights, and uninstalls.
# Downloads about 140 MB (PostgreSQL and Qdrant)
# on every run, so it is not part of CI or `validate-dev`.
[group('quality')]
native-check work='':
    {{ DEV_RUN }} env {{ dev_dirs }} CARGO_INCREMENTAL=1 RUSTC_WRAPPER= {{ dev_linker }} cargo build-clif --locked --bin mash --bin mash-server
    bash tools/stage-connector-readers.sh --profile "{{ DEV_TARGET_DIR }}/debug"
    {{ DEV_RUN }} env {{ dev_dirs }} bash tools/native-service-check.sh "{{ DEV_TARGET_DIR }}/debug/mash" - "{{ work }}"

# The bounded protocol models in protocol/ and their expected counterexamples
[group('quality')]
protocol-check:
    {{ DEV_RUN }} bash protocol/check.sh

# Check the history skill's generated files and its examples
[group('quality')]
check-skills:
    bash tools/generate-history-skill.sh --check
    cargo test-clif --locked --lib -E 'test(history_skill_)' --no-tests fail

# Regenerate the history skill's generated files
[group('quality')]
generate-skills:
    bash tools/generate-history-skill.sh

# Rewrite the generated contract files (all, or the FILES named); land runs it after a rebase
[group('quality')]
generate-contracts *FILES:
    bash tools/generate-contracts.sh {{ FILES }}

# Rewrite docs/tools.md from the MCP tool definitions
[group('quality')]
generate-docs:
    MASH_WRITE_TOOL_REFERENCE=1 cargo test-clif --locked --lib -E 'test(tool_reference_is_current)' --no-tests fail

# Install the pinned cargo-mutants for the mutation audits
[group('quality')]
mutation-tools:
    bash tools/mutation-check.sh --install-tools

# The revision and freshness mutation audit: a baseline, then isolated mutations
[group('quality')]
mutation-check:
    {{ DEV_RUN }} bash tools/mutation-check.sh

# The certification mutation audit (Store::certify)
[group('quality')]
mutation-certification:
    {{ DEV_RUN }} bash tools/mutation-check.sh --certification

# The runtime mutation audit
[group('quality')]
mutation-runtime:
    {{ DEV_RUN }} bash tools/mutation-check.sh --runtime

# ---- deploy -----------------------------------------------------------------

# Verify deployment revision refusals without accessing a service
[group('test')]
deploy-revision-check:
    bash tools/test-deploy-revision.sh

# A clean tree at origin/main for deploys and releases; prints its path
[group('deploy')]
deploy-tree:
    bash tools/worktree.sh deploy-tree

# Check services, credentials and install access on TARGETS; installs nothing
[group('deploy')]
[positional-arguments]
preflight +targets:
    cd "$(bash tools/worktree.sh deploy-tree)" && bash tools/fleet.sh preflight "$@"

# Deploy origin/main to TARGETS from the deploy tree (--source-build always compiles)
[group('deploy')]
[positional-arguments]
deploy +targets:
    cd "$(bash tools/worktree.sh deploy-tree)" && bash tools/fleet.sh deploy "$@"

# Install a published release's assets on TARGETS: VERSION is vX.Y.Z
[group('deploy')]
[positional-arguments]
deploy-release version +targets:
    cd "$(bash tools/worktree.sh deploy-tree)" && bash tools/fleet.sh deploy --release "$@"

# Probe the installed build, contract and readiness on TARGETS
[group('deploy')]
[positional-arguments]
check +targets:
    cd "$(bash tools/worktree.sh deploy-tree)" && bash tools/fleet.sh check "$@"

# Another fleet operation from the deploy tree: doctor, sync, replay-views, watch-status, ...
[group('deploy')]
[positional-arguments]
fleet operation +targets:
    cd "$(bash tools/worktree.sh deploy-tree)" && bash tools/fleet.sh "$@"

# Validate the Compose configuration, the service bundle and its installer
[group('deploy')]
compose-check:
    uv run --no-project python deployment/compose/test_compose.py

# Pack the service bundle a release publishes (compose.yaml, server.toml, install.sh)
[group('deploy')]
[positional-arguments]
service-bundle version output:
    bash tools/service-bundle.sh "$1" "$2"

# Boot and restart a disposable Compose stack using an explicitly built Linux binary
[group('deploy')]
[positional-arguments]
compose-smoke binary:
    {{ DEV_RUN }} bash deployment/compose/smoke.sh "$1"

# ---- release ----------------------------------------------------------------

# Install the pinned cargo-release that tools/release.sh is written against
[group('release')]
release-tools:
    bash tools/release.sh --install-tools

# Cut release X.Y.Z from the deploy tree (--dry-run rehearses, --resume continues)
[arg('dry_run', long='dry-run', value='--dry-run')]
[arg('resume', long='resume', value='--resume')]
[group('release')]
release version dry_run='' resume='':
    cd "$(bash tools/worktree.sh deploy-tree)" && bash tools/release.sh {{ dry_run }} {{ resume }} "{{ version }}"

# ---- design -----------------------------------------------------------------

# Take the guides' screenshots again (assets/screenshots)
[group('design')]
[positional-arguments]
screenshots *args:
    pnpm --dir site screenshots "$@"

# The Raycast extension in a throwaway macOS VM: run, build-image, push-image, list, clean
[group('design')]
[positional-arguments]
mac-vm command='run' *args:
    bash tools/mac-vm.sh "$@"

# The Raycast Store screenshots, taken in the macOS VM: [--mash PATH] [--keep]
[group('design')]
[positional-arguments]
store-shots *args:
    bash tools/mac-vm.sh store-shots "$@"

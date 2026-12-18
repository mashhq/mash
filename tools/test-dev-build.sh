#!/usr/bin/env bash
set -euo pipefail
# Exercise the default independently of the caller's validation concurrency.
unset MASH_TEST_THREADS
fixture_variables=(MASH_TEST_POSTGRES_URL MASH_TEST_ANALYTICS_POSTGRES_URL MASH_TEST_QDRANT_URL MASH_TEST_QDRANT_GRPC_URL)
unset "${fixture_variables[@]}" MASH_TEST_POSTGRES_ADMIN_URL
repository=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
scratch=$(mktemp -d "${TMPDIR:?}/dev-build-test.XXXXXXXX")
cleanup() {
    if [[ -f "$scratch/compiler-daemon.pid" ]]; then kill -TERM "$(cat "$scratch/compiler-daemon.pid")" 2>/dev/null || true; fi
    rm -rf "$scratch"
}
trap cleanup EXIT
mkdir -p "$scratch/repository/tools" "$scratch/repository/app" "$scratch/repository/dashboard" "$scratch/bin" "$scratch/target"
cp "$repository/tools/build-dev-linux.sh" "$scratch/repository/tools/"
cp "$repository/tools/stage-connector-readers.sh" "$scratch/repository/tools/"
mkdir -p "$scratch/repository/packaging/connectors/agent-readers"
cp "$repository/packaging/connectors/agent-readers/connectors.toml" "$scratch/repository/packaging/connectors/agent-readers/"
cp "$repository/justfile" "$scratch/repository/"
cp "$repository/tools/check_file_lines.py" "$repository/tools/file_growth.py" "$scratch/repository/tools/"
for helper in generate-history-skill test-dev-api test-systemd-api test-dev-build test-install-shell test-run-ansible test-controller-environment test-ansible; do
    printf '#!/usr/bin/env bash\nexit 0\n' > "$scratch/repository/tools/$helper.sh"
done
printf 'printf "controller\\n" >> "$TEST_BUILD_CALLS"\n' > "$scratch/repository/tools/controller-environment.sh"
printf source > "$scratch/repository/app/source.rs"
git -C "$scratch/repository" init -q
git -C "$scratch/repository" add app/source.rs
fixture_commit() {
    git -C "$scratch/repository" -c core.hooksPath=/dev/null -c user.name=Fixture \
        -c user.email=fixture@example.invalid commit --allow-empty -qm fixture
}
fixture_commit
cat > "$scratch/bin/cargo" <<'CARGO'
#!/usr/bin/env bash
if [[ $1 == --version ]]; then echo cargo-fixture; exit 0; fi
printf '%s\n' "$*" >> "$TEST_BUILD_CALLS"
if [[ $1 == test-clif && -e $TEST_BUILD_FAIL ]]; then exit 1; fi
if [[ $1 == clippy && -e $TEST_BUILD_CLIPPY_FAIL ]]; then exit 1; fi
if [[ $1 == test-clif && -e $TEST_BUILD_MUTATE ]]; then echo changed >> app/source.rs; fi
if [[ $* == *'--bin mash-agent-connector'* ]]; then
    profile=debug
    [[ $* != *--release* ]] || profile=release
    mkdir -p "$CARGO_TARGET_DIR/$profile"
    printf 'reader fixture\n' > "$CARGO_TARGET_DIR/$profile/mash-agent-connector"
fi
if [[ $1 == build && ! -e $TEST_BUILD_CHILD ]]; then
    sleep 60 >/dev/null 2>&1 &
    echo "$!" > "$TEST_BUILD_CHILD"
fi
CARGO
cat > "$scratch/bin/pnpm" <<'PNPM'
#!/usr/bin/env bash
set -euo pipefail
[[ $PWD == */repository/dashboard ]]
printf 'pnpm %s\n' "$*" >> "$TEST_BUILD_CALLS"
if [[ $1 == run && -e $TEST_BUILD_FRONTEND_FAIL ]]; then exit 1; fi
PNPM
printf '#!/usr/bin/env bash\necho "${TEST_BUILD_COMPILER_VERSION:-rustc-fixture}"\n' > "$scratch/bin/rustc"
chmod 755 "$scratch/bin/cargo" "$scratch/bin/rustc" "$scratch/bin/pnpm"
export PATH="$scratch/bin:$PATH" CARGO_TARGET_DIR="$scratch/target"
export TEST_BUILD_CALLS="$scratch/calls" TEST_BUILD_FAIL="$scratch/fail" TEST_BUILD_MUTATE="$scratch/mutate"
export TEST_BUILD_CHILD="$scratch/compiler-daemon.pid"
export TEST_BUILD_CLIPPY_FAIL="$scratch/clippy-fail"
export TEST_BUILD_FRONTEND_FAIL="$scratch/frontend-fail"
run_build() { timeout 10 bash "$scratch/repository/tools/build-dev-linux.sh" "$@"; }
# The loop is started as people start it: `just iterate`, with the launcher off.
iterate() {
    timeout 10 just --justfile "$scratch/repository/justfile" DEV_RUN= \
        DEV_TMPDIR="$TMPDIR" DEV_TARGET_DIR="$scratch/target" iterate "$@" >/dev/null
}
iterate 'test(contract)'
[[ $(sed -n '1p' "$TEST_BUILD_CALLS") == 'fmt --check' ]]
# Clippy and the tests run at the same time, so their order is not fixed.
grep -q '^clippy' "$TEST_BUILD_CALLS"
grep -Fxq 'test-clif --locked -p mash-app --lib -E test(contract) --no-tests fail --test-threads 4' "$TEST_BUILD_CALLS"
[[ $(wc -l < "$TEST_BUILD_CALLS") == 3 ]]
# A Clippy failure fails the loop, and the tests still ran and reported.
: > "$TEST_BUILD_CALLS"
touch "$TEST_BUILD_CLIPPY_FAIL"
if run_build --focused 'test(contract)' >/dev/null 2>&1; then echo 'Failed focused Clippy was accepted.' >&2; exit 1; fi
grep -q '^test-clif' "$TEST_BUILD_CALLS"
rm -f "$TEST_BUILD_CLIPPY_FAIL"
touch "$TEST_BUILD_FAIL"
if run_build --focused 'test(contract)' >/dev/null 2>&1; then echo 'Failed focused tests were accepted.' >&2; exit 1; fi
rm -f "$TEST_BUILD_FAIL"
# One crate's tests can be built alone.
: > "$TEST_BUILD_CALLS"
iterate 'test(contract)' --package mash-ingest
grep -Fxq 'test-clif --locked -p mash-ingest --lib -E test(contract) --no-tests fail --test-threads 4' "$TEST_BUILD_CALLS"
# Integration targets are built on request, or when the filter names a binary.
: > "$TEST_BUILD_CALLS"
iterate 'test(contract)' --targets all
grep -Fxq 'test-clif --locked -E test(contract) --no-tests fail --test-threads 4' "$TEST_BUILD_CALLS"
: > "$TEST_BUILD_CALLS"
run_build --focused 'binary(cli_contract)' >/dev/null
[[ -x "$scratch/target/debug/connectors/agent-readers/mash-agent-connector" ]]
grep -Fxq 'test-clif --locked -E binary(cli_contract) --no-tests fail --test-threads 4' "$TEST_BUILD_CALLS"
[[ -z $(find "$scratch/target" -name '*.ok' -print -quit) ]]
# Full modes fail before any Cargo command when ordinary fixtures are absent.
# The focused loop above intentionally succeeded without fixture endpoints.
expect_missing_fixtures() {
    : > "$TEST_BUILD_CALLS"
    local status=0
    run_build "$@" >"$scratch/prerequisites.log" 2>&1 || status=$?
    [[ $status == 2 && ! -s $TEST_BUILD_CALLS ]]
    grep -Fq 'requires disposable test fixtures' "$scratch/prerequisites.log"
    ! grep -Fq '://' "$scratch/prerequisites.log"
}
expect_missing_fixtures
for fixture_variable in "${fixture_variables[@]}"; do
    grep -Fq "$fixture_variable" "$scratch/prerequisites.log"
done
expect_missing_fixtures --validate-only
# Synthetic values are only consumed by fake Cargo; no service is contacted.
export MASH_TEST_POSTGRES_URL='postgres://fixture-owner:private-fixture-secret@127.0.0.1:1/history'
export MASH_TEST_ANALYTICS_POSTGRES_URL='postgres://fixture-reader:private-fixture-secret@127.0.0.1:1/history'
export MASH_TEST_QDRANT_URL='http://127.0.0.1:1'
export MASH_TEST_QDRANT_GRPC_URL='http://127.0.0.1:2'
for fixture_variable in "${fixture_variables[@]}"; do
    (
        unset "$fixture_variable"
        expect_missing_fixtures --validate-only
        grep -Fq "$fixture_variable" "$scratch/prerequisites.log"
        export "$fixture_variable="
        expect_missing_fixtures
        grep -Fq "$fixture_variable" "$scratch/prerequisites.log"
    )
done
: > "$TEST_BUILD_CALLS"
touch "$TEST_BUILD_CLIPPY_FAIL"
if run_build >/dev/null 2>&1; then echo 'Failed Clippy was accepted.' >&2; exit 1; fi
[[ $(wc -l < "$TEST_BUILD_CALLS") == 2 ]]
rm -f "$TEST_BUILD_CLIPPY_FAIL"
: > "$TEST_BUILD_CALLS"
run_build --validate-only >/dev/null
[[ $(grep -c '^test-clif' "$TEST_BUILD_CALLS") == 1 ]]
grep -Fxq 'test-clif --locked --profile ci --test-threads 4' "$TEST_BUILD_CALLS"
MASH_TEST_THREADS=1 run_build --validate-only >/dev/null
grep -Fxq 'test-clif --locked --profile ci --test-threads 1' "$TEST_BUILD_CALLS"
[[ $(grep -c '^test-clif' "$TEST_BUILD_CALLS") == 2 ]]
if MASH_TEST_THREADS=0 run_build --validate-only >/dev/null 2>&1; then echo 'Invalid concurrency was accepted.' >&2; exit 1; fi
: > "$TEST_BUILD_CALLS"
run_build --validate-only >/dev/null
[[ $(grep -c '^test-clif' "$TEST_BUILD_CALLS") == 0 ]]
! grep -q '^build --release' "$TEST_BUILD_CALLS"
run_build >/dev/null
[[ $(grep -c '^test-clif' "$TEST_BUILD_CALLS") == 0 ]]
[[ -x "$scratch/target/release/connectors/agent-readers/mash-agent-connector" ]]
grep -Fxq 'pnpm install --frozen-lockfile' "$TEST_BUILD_CALLS"
grep -Fxq 'pnpm run build' "$TEST_BUILD_CALLS"
run_build >/dev/null
[[ $(grep -c '^test-clif' "$TEST_BUILD_CALLS") == 0 ]]
[[ $(grep -c '^build --release' "$TEST_BUILD_CALLS") == 2 ]]
fixture_commit
run_build >/dev/null
MASH_BUILD_REVISION=1111111111111111111111111111111111111111 run_build >/dev/null
[[ $(grep -c '^test-clif' "$TEST_BUILD_CALLS") == 0 ]]
[[ $(grep -c '^build --release' "$TEST_BUILD_CALLS") == 4 ]]
run_build --validate-only >/dev/null
[[ $(grep -c '^build --release' "$TEST_BUILD_CALLS") == 4 ]]
printf changed >> "$scratch/repository/app/source.rs"
run_build >/dev/null
[[ $(grep -c '^test-clif' "$TEST_BUILD_CALLS") == 1 ]]
touch "$TEST_BUILD_FAIL"
printf changed >> "$scratch/repository/app/source.rs"
if run_build >/dev/null 2>&1; then echo 'Failed gates were accepted.' >&2; exit 1; fi
rm "$TEST_BUILD_FAIL"
run_build >/dev/null
[[ $(grep -c '^test-clif' "$TEST_BUILD_CALLS") == 3 ]]
touch "$TEST_BUILD_MUTATE"
printf changed >> "$scratch/repository/app/source.rs"
if run_build >/dev/null 2>&1; then echo 'Changing source was certified.' >&2; exit 1; fi
rm "$TEST_BUILD_MUTATE"
run_build >/dev/null
[[ $(grep -c '^test-clif' "$TEST_BUILD_CALLS") == 5 ]]
TEST_BUILD_COMPILER_VERSION=rustc-new run_build >/dev/null
[[ $(grep -c '^test-clif' "$TEST_BUILD_CALLS") == 6 ]]
RUSTFLAGS=test-flags run_build >/dev/null
[[ $(grep -c '^test-clif' "$TEST_BUILD_CALLS") == 7 ]]
rm "$scratch/repository/app/source.rs"
run_build >/dev/null
[[ $(grep -c '^test-clif' "$TEST_BUILD_CALLS") == 8 ]]
builds_before_failure=$(grep -c '^build --release' "$TEST_BUILD_CALLS")
touch "$TEST_BUILD_FRONTEND_FAIL"
if run_build >/dev/null 2>&1; then echo 'Failed frontend build was accepted.' >&2; exit 1; fi
[[ $(grep -c '^build --release' "$TEST_BUILD_CALLS") == "$builds_before_failure" ]]
echo 'Development build gate reuse and invalidation checks passed.'

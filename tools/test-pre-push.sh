#!/usr/bin/env bash
# Checks tools/pre-push.sh and the tracked hook in a throwaway repository with
# a bare remote: a clean change passes, a too-long file and a mis-formatted
# file stop the push with the fix named, only changed files reach the linters,
# the pushed commit is judged and not a differing working tree, and
# --no-verify still pushes.
set -euo pipefail
repository=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
scratch=$(mktemp -d "${TMPDIR:-/tmp}/pre-push-test.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT
fail() {
    printf 'FAIL %s\n' "$1" >&2
    [[ ! -f $scratch/output ]] || sed 's/^/  /' "$scratch/output" >&2
    exit 1
}
git() {
    command git -c user.name=Fixture -c user.email=fixture@example.invalid -c init.defaultBranch=main "$@"
}
commit() {
    git -C "$work" add -A
    git -C "$work" commit -qm "$1"
}
# expect STATUS NAME [PATTERN]: run the check against origin/main and compare.
expect() {
    local status=$1 name=$2 pattern=${3:-} actual=0
    (cd "$work" && bash tools/pre-push.sh) > "$scratch/output" 2>&1 || actual=$?
    [[ $actual == "$status" ]] || fail "$name: exit $actual, expected $status"
    [[ -z $pattern ]] || grep -Eq "$pattern" "$scratch/output" || fail "$name: no line matching $pattern"
}
reset_work() {
    git -C "$work" reset -q --hard origin/main
}

git init -q --bare "$scratch/remote.git"
work=$scratch/work
git init -q "$work"
mkdir -p "$work/tools" "$work/.githooks" "$work/src" "$work/dashboard/src/lib" "$work/dashboard/node_modules/.bin"
cp "$repository/tools/pre-push.sh" "$repository/tools/install-hooks.sh" \
    "$repository/tools/check_file_lines.py" "$repository/tools/file_growth.py" \
    "$repository/tools/check_css_budget.py" "$repository/tools/target-dir.sh" \
    "$repository/tools/check_cranelift_aliases.py" "$work/tools/"
cp -r "$repository/tools/checks" "$work/tools/checks"
cp "$repository/.githooks/pre-push" "$work/.githooks/"
: > "$work/tools/file-lines-baseline.txt"
printf '[package]\nname = "fixture"\nversion = "0.0.0"\nedition = "2021"\n' > "$work/Cargo.toml"
mkdir -p "$work/.cargo"
cat > "$work/.cargo/config.toml" <<'CARGO'
[alias]
build-clif = ["build", "-Zcodegen-backend", "--config", "profile.dev.package.fixture.codegen-backend=\"cranelift\""]
run-clif = ["run", "-Zcodegen-backend", "--config", "profile.dev.package.fixture.codegen-backend=\"cranelift\""]
test-clif = ["nextest", "run", "-Zcodegen-backend", "--config", "profile.dev.package.fixture.codegen-backend=\"cranelift\""]
CARGO
printf 'pub fn one() -> u8 {\n    1\n}\n' > "$work/src/lib.rs"
printf 'export const a = 1;\n' > "$work/dashboard/src/lib/a.ts"
printf 'export const b = 1;\n' > "$work/dashboard/src/lib/b.ts"
printf '.a {\n  margin: 0;\n}\n' > "$work/dashboard/src/global.css"
printf '{"watched": ["dashboard/src/*.css"], "files": {"dashboard/src/global.css": 3}}\n' > "$work/tools/css-budget.json"
printf 'node_modules/\n' > "$work/.gitignore"
# A stand-in Biome: records the files it was given and rejects a marked one.
cat > "$work/dashboard/node_modules/.bin/biome" <<'BIOME'
#!/usr/bin/env bash
shift 2
printf '%s\n' "$@" >> "$BIOME_CALLS"
! grep -q MISFORMATTED "$@"
BIOME
chmod +x "$work/dashboard/node_modules/.bin/biome"
export BIOME_CALLS=$scratch/biome-calls
commit fixture
git -C "$work" remote add origin "$scratch/remote.git"
git -C "$work" push -q origin main
bash "$work/tools/install-hooks.sh" > /dev/null
[[ $(git -C "$work" config core.hooksPath) == .githooks ]] || fail 'install-hooks sets core.hooksPath'

expect 0 'nothing changed' 'no changed files'

printf 'A note.\n' > "$work/notes.md"
commit docs
expect 0 'a change outside every checked area runs no check' 'none of the quick checks covers'
reset_work

seq 1 501 | sed 's/^/const LINE_&: u16 = &;/' > "$work/src/long.rs"
commit long
expect 1 'a file over the limit' 'pre-push FAILED +line limit .*check_file_lines'
grep -q 'src/long.rs' "$scratch/output" || fail 'the long file is named'
git -C "$work" push -q origin main > "$scratch/output" 2>&1 && fail 'the hook lets a too-long file through'
grep -q 'pre-push FAILED' "$scratch/output" || fail 'the hook reports the failure'
[[ $(git -C "$scratch/remote.git" rev-parse main) != $(git -C "$work" rev-parse HEAD) ]] || fail 'a refused push reached the remote'
reset_work

# The case that reached CI: the committed file is too long while the copy on
# disk, edited since, is short. The commit is what gets pushed, so it is what
# gets checked; --worktree asks about the files on disk instead.
seq 1 501 | sed 's/^/const LINE_&: u16 = &;/' > "$work/src/long.rs"
commit long
printf 'const SHORT: u16 = 1;\n' > "$work/src/long.rs"
printf 'export const stray = 1; // MISFORMATTED\n' > "$work/dashboard/src/lib/untracked.ts"
expect 1 'a too-long commit under a shorter working copy' 'pre-push FAILED +line limit'
grep -q 'temporary checkout' "$scratch/output" || fail 'a differing working tree is not trusted'
(cd "$work" && bash tools/pre-push.sh --worktree) > "$scratch/output" 2>&1 || fail '--worktree checks the files on disk'
git -C "$work" push -q origin main > "$scratch/output" 2>&1 && fail 'the hook lets a too-long commit through under a shorter working copy'
grep -Eq 'pre-push FAILED +line limit' "$scratch/output" || fail 'the hook names the line limit'
[[ $(git -C "$work" worktree list | wc -l) == 1 ]] || fail 'the temporary checkout is removed'
[[ $(cat "$work/src/long.rs") == 'const SHORT: u16 = 1;' ]] || fail 'the working tree is left alone'
rm "$work/dashboard/src/lib/untracked.ts"
reset_work

if (cd "$work" && cargo fmt --version) > /dev/null 2>&1; then
    printf 'pub fn one()->u8{1}\n' > "$work/src/lib.rs"
    commit misformatted
    expect 1 'a mis-formatted Rust file' 'pre-push FAILED +cargo fmt +-> +fix: cargo fmt'
    reset_work
else
    echo 'pre-push: skipped the rustfmt case; cargo fmt is not installed'
fi

printf '.b {\n  margin: 0;\n}\n' >> "$work/dashboard/src/global.css"
commit css
expect 1 'a global stylesheet that grew' 'pre-push FAILED +css budget .*Tailwind utilities'
grep -q 'dashboard/src/global.css: 6 lines, 3 over its budget of 3' "$scratch/output" || fail 'the grown stylesheet is named'
reset_work
printf '.a {\n}\n' > "$work/dashboard/src/global.css"
commit css
expect 1 'a global stylesheet that shrank without its budget' 'check_css_budget.py --update'
(cd "$work" && python3 -B tools/check_css_budget.py --update) > /dev/null || fail 'the budget is lowered'
commit budget
expect 0 'a global stylesheet that shrank with its budget' 'css budget'
reset_work

# The structural remainder runs through tools/checks: the fixture's only
# workspace package is `fixture`, so an alias set naming it passes and one
# missing it fails. The architecture and seams scripts are not in the
# fixture, so the scoped runner skips them with a note.
printf '# the Cranelift aliases\n' >> "$work/.cargo/config.toml"
commit cranelift
expect 0 'the Cranelift aliases cover the workspace' 'ok +structural checks'
sed -i '/test-clif/d' "$work/.cargo/config.toml"
commit cranelift-missing
expect 1 'a workspace crate missing from an alias' 'pre-push FAILED +structural checks'
grep -q 'test-clif does not name fixture' "$scratch/output" || fail 'the missing alias entry is named'
reset_work

: > "$BIOME_CALLS"
printf 'export const a = 2; // MISFORMATTED\n' > "$work/dashboard/src/lib/a.ts"
commit biome
expect 1 'a dashboard file Biome rejects' 'pre-push FAILED +biome \(dashboard\).*biome check --write src/lib/a.ts'
[[ $(cat "$BIOME_CALLS") == src/lib/a.ts ]] || fail 'Biome is given only the changed file'
grep -Eq 'skip +dashboard theme test' "$scratch/output" || fail 'a missing test runner is a note, not a failure'

git -C "$work" push -q --no-verify origin main > "$scratch/output" 2>&1 || fail '--no-verify pushes'
[[ $(git -C "$scratch/remote.git" rev-parse main) == $(git -C "$work" rev-parse HEAD) ]] || fail '--no-verify reached the remote'

printf 'export const a = 3;\n' > "$work/dashboard/src/lib/a.ts"
commit repaired
git -C "$work" push -q origin main > "$scratch/output" 2>&1 || fail 'the hook passes a repaired change'

# svelte-check runs on a dashboard source change, but only with node_modules
# installed from the commit's own lock.
cat > "$work/dashboard/node_modules/.bin/svelte-check" <<'CHECK'
#!/usr/bin/env bash
! grep -rq TYPEERROR src
CHECK
chmod +x "$work/dashboard/node_modules/.bin/svelte-check"
printf 'lockfileVersion: 9\n' > "$work/dashboard/pnpm-lock.yaml"
mkdir -p "$work/dashboard/node_modules/.pnpm"
cp "$work/dashboard/pnpm-lock.yaml" "$work/dashboard/node_modules/.pnpm/lock.yaml"
commit lock
git -C "$work" push -q --no-verify origin main
printf 'export const a: number = "TYPEERROR";\n' > "$work/dashboard/src/lib/a.ts"
commit typed
expect 1 'a dashboard type error' 'pre-push FAILED +svelte-check .*pnpm run check'
printf 'lockfileVersion: 8\n' > "$work/dashboard/node_modules/.pnpm/lock.yaml"
expect 0 'node_modules from another lock' 'skip +svelte-check: dashboard/node_modules does not match pnpm-lock.yaml'
cp "$work/dashboard/pnpm-lock.yaml" "$work/dashboard/node_modules/.pnpm/lock.yaml"
reset_work

# The browser-spec mapping test runs on a dashboard or e2e change.
mkdir -p "$work/dashboard/e2e"
cat > "$work/tools/test_affected_tests.py" <<'MAPPING'
import pathlib
import unittest


class Mapping(unittest.TestCase):
    def test_every_spec_is_mapped(self):
        root = pathlib.Path(__file__).resolve().parent.parent
        self.assertFalse((root / "dashboard/e2e/unmapped.spec.ts").exists())
MAPPING
commit mapping
git -C "$work" push -q --no-verify origin main
printf 'export {};\n' > "$work/dashboard/e2e/unmapped.spec.ts"
commit spec
expect 1 'a browser spec missing from the mapping' 'pre-push FAILED +browser spec mapping .*affected\.json'
reset_work

# The history skill builds Rust, so only in this checkout and only into the
# shared target directory; a stand-in generator records how it was run.
cat > "$work/tools/generate-history-skill.sh" <<'SKILL'
#!/usr/bin/env bash
printf '%s %s %s\n' "$CARGO_TARGET_DIR" "$MASH_CONTRACT_BASE" "$*" > "$SKILL_CALLS"
! grep -rq STALE plugins
SKILL
mkdir -p "$work/plugins/mash" "$scratch/target" "$scratch/home"
printf '{"version": "0.1.0"}\n' > "$work/plugins/mash/plugin.json"
commit skill
git -C "$work" push -q --no-verify origin main
base=$(git -C "$work" rev-parse HEAD)
export SKILL_CALLS=$scratch/skill-calls
if command -v cargo > /dev/null; then
    printf '{"version": "STALE"}\n' > "$work/plugins/mash/plugin.json"
    commit stale
    HOME=$scratch/home CARGO_TARGET_DIR=$scratch/target expect 1 'a stale history skill' 'pre-push FAILED +history skill'
    [[ $(cat "$SKILL_CALLS") == "$scratch/target $base --check" ]] || fail "the skill check ran as: $(cat "$SKILL_CALLS")"
    rm "$SKILL_CALLS"
    HOME=$scratch/home CARGO_TARGET_DIR=$scratch/missing expect 0 'no target directory' 'skip +history skill: no Cargo target directory yet'
    # Unset, the checkout's own target is used (tools/target-dir.sh): a main checkout's is ROOT/integrated.
    mkdir -p "$scratch/targets/integrated"
    (
        unset CARGO_TARGET_DIR DEV_TARGET_DIR
        HOME=$scratch/home MASH_TARGET_ROOT=$scratch/targets expect 1 'the checkout'"'"'s own target' 'pre-push FAILED +history skill'
    ) || exit 1
    [[ $(cat "$SKILL_CALLS") == "$scratch/targets/integrated $base --check" ]] || fail "the skill check built in: $(cat "$SKILL_CALLS")"
    rm "$SKILL_CALLS"
    printf 'scratch\n' > "$work/notes.md"
    HOME=$scratch/home CARGO_TARGET_DIR=$scratch/target expect 0 'a checkout that differs from the commit' 'skip +history skill: this checkout differs'
    [[ ! -e $SKILL_CALLS ]] || fail 'the skill check built in a temporary checkout'
    rm "$work/notes.md"
    reset_work
else
    echo 'pre-push: skipped the history skill case; cargo is not installed'
fi

# The shared server's contract test builds Rust the same way. A stand-in
# cargo on PATH records how it was run and fails while the committed contract
# is marked stale; it runs for a server change and for a typed file elsewhere
# that derives a JSON schema, and not for other Rust files.
if command -v cargo > /dev/null; then
    mkdir -p "$scratch/bin" "$work/docs/internal" "$work/crates/mash-server/src" "$work/crates/mash-model/src"
    cat > "$scratch/bin/cargo" <<'CARGO'
#!/usr/bin/env bash
[[ $1 == test-clif ]] || exec "$REAL_CARGO" "$@"
printf '%s %s\n' "$CARGO_TARGET_DIR" "$*" > "$CONTRACT_CALLS"
! grep -q STALE docs/internal/shared-server-openapi.json
CARGO
    chmod +x "$scratch/bin/cargo"
    export REAL_CARGO=$(command -v cargo) CONTRACT_CALLS=$scratch/contract-calls
    printf '{}\n' > "$work/docs/internal/shared-server-openapi.json"
    printf '[package]\nname = "mash-server"\n' > "$work/crates/mash-server/Cargo.toml"
    printf 'pub struct Plain;\n' > "$work/crates/mash-model/src/plain.rs"
    printf '#[derive(JsonSchema)]\npub struct Typed;\n' > "$work/crates/mash-model/src/typed.rs"
    commit contract
    git -C "$work" push -q --no-verify origin main
    run_contract() { PATH=$scratch/bin:$PATH HOME=$scratch/home CARGO_TARGET_DIR=$scratch/target expect "$@"; }
    printf '{"stale": "STALE"}\n' > "$work/docs/internal/shared-server-openapi.json"
    commit stale-contract
    run_contract 1 'a stale server contract' 'pre-push FAILED +server contract .*MASH_WRITE_CONTRACT=1'
    grep -q "^$scratch/target test-clif --locked -p mash-server --lib -E test(committed_server_contract_matches_the_routes) --no-tests fail$" "$CONTRACT_CALLS" ||
        fail "the contract check ran as: $(cat "$CONTRACT_CALLS")"
    reset_work
    rm -f "$CONTRACT_CALLS"
    printf '[package]\nname = "mash-server"\nversion = "1.0.0"\n' > "$work/crates/mash-server/Cargo.toml"
    commit server
    run_contract 0 'a server change' 'ok +server contract'
    reset_work
    printf '#[derive(JsonSchema)]\npub struct Typed(u8);\n' > "$work/crates/mash-model/src/typed.rs"
    commit typed
    run_contract 0 'a typed model change' 'ok +server contract'
    reset_work
    rm -f "$CONTRACT_CALLS"
    printf 'pub struct Plain(u8);\n' > "$work/crates/mash-model/src/plain.rs"
    commit plain
    run_contract 0 'an untyped Rust change' ''
    [[ ! -e $CONTRACT_CALLS ]] || fail 'the contract check ran for a file without a JSON schema'
    printf '{"stale": "STALE"}\n' > "$work/docs/internal/shared-server-openapi.json"
    commit stale-again
    printf 'scratch\n' > "$work/notes.md"
    run_contract 0 'a checkout that differs from the commit' 'skip +server contract: this checkout differs'
    [[ ! -e $CONTRACT_CALLS ]] || fail 'the contract check built in a temporary checkout'
    rm "$work/notes.md"
    reset_work
else
    echo 'pre-push: skipped the server contract case; cargo is not installed'
fi

# main of the real repository takes changes through the merge queue: the hook
# refuses any other push there, unless `land --direct` vouches for the commit.
head=$(git -C "$work" rev-parse HEAD)
hook() { (cd "$work" && printf 'refs/heads/x %s %s %s\n' "$head" "$1" "$head" | "${@:3}" bash tools/pre-push.sh --hook origin "$2") > "$scratch/output" 2>&1; }
for url in https://github.com/mashhq/mash.git git@github.com:mashhq/mash https://github.com/mashhq/mash/; do
    ! hook refs/heads/main "$url" env || fail "the hook lets a push to main of $url through"
    grep -q 'only through the merge queue' "$scratch/output" || fail 'the refusal does not name the merge queue'
done
hook refs/heads/work/x https://github.com/mashhq/mash.git env || fail 'the hook refuses a work branch'
hook refs/heads/main https://github.com/someone/mash.git env || fail "the hook refuses a fork's main"
hook refs/heads/main https://github.com/mashhq/mash.git env "MASH_PRE_PUSH_CHECKED=$head" || fail 'the hook refuses the commit land --direct checked'
hook refs/heads/main https://github.com/mashhq/mash.git env MASH_PUSH_MAIN=1 || fail 'the hook refuses the release script'
rm -f "$scratch/output"
echo 'pre-push: ok'

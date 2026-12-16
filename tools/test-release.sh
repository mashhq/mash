#!/usr/bin/env bash
# tools/release.sh against a throwaway clone of this checkout with a bare
# repository as its origin and a fake `gh`: the dry run, the refusals, a whole
# release through the merge queue (played by tools/fake-queue-gh.sh),
# resuming one that stopped, and the direct push kept for emergencies. Nothing
# reaches the real remote and no real tag is made.
set -euo pipefail
repository=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
scratch=$(mktemp -d "${TMPDIR:-/tmp}/release-test.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT
export GIT_AUTHOR_NAME=Fixture GIT_AUTHOR_EMAIL=fixture@example.invalid
export GIT_COMMITTER_NAME=Fixture GIT_COMMITTER_EMAIL=fixture@example.invalid
fail() {
    printf 'FAIL %s\n' "$1" >&2
    [[ ! -f $scratch/output ]] || sed 's/^/  /' "$scratch/output" >&2
    exit 1
}
refused() { # refused NAME PATTERN COMMAND...: the command fails and says why
    local name=$1 pattern=$2
    shift 2
    if "$@" > "$scratch/output" 2>&1; then fail "$name: was not refused"; fi
    grep -Eq "$pattern" "$scratch/output" || fail "$name: no message matching $pattern"
}

# The fake reports each workflow's newest run for a commit from a file,
# runs/WORKFLOW/COMMIT holding "status conclusion id", and serves one artifact.
# Pull requests and the merge queue are the shared fake's.
mkdir -p "$scratch/bin" "$scratch/runs"
cat > "$scratch/bin/gh" <<'GH'
#!/usr/bin/env bash
set -euo pipefail
case "$1" in pr | api | repo) exec bash "$FAKE_QUEUE_TOOL" "$@" ;; esac
echo "$*" >> "$FAKE_GH/calls"
area=$1 action=$2
shift 2
subject='' workflow='' commit='' directory=''
while [[ $# -gt 0 ]]; do
    case "$1" in
        --repo | --json | --jq | --limit | --name | --pattern) shift 2 ;;
        --workflow) workflow=$2; shift 2 ;;
        --commit) commit=$2; shift 2 ;;
        --dir) directory=$2; shift 2 ;;
        *) subject=$1; shift ;;
    esac
done
case "$area $action" in
    'run list') cat "$FAKE_GH/runs/$workflow/$commit" 2>/dev/null || echo 'none  ' ;;
    'run download')
        for package in MashHQ.Mash MashHQ.Mash.CLI; do
            mkdir -p "$directory/$package"
            echo "PackageVersion: fixture" > "$directory/$package/$package.yaml"
        done ;;
    'release download')
        for archive in mash-x86_64-pc-windows-msvc.zip mash-aarch64-pc-windows-msvc.zip; do
            printf '%064d  %s\n' 7 "$archive"
        done > "$directory/SHA256SUMS" ;;
    *) echo "unexpected gh $area $action" >&2; exit 2 ;;
esac
GH
chmod 755 "$scratch/bin/gh"
cat > "$scratch/bin/mash" <<'MASH'
#!/usr/bin/env bash
touch "$FAKE_GH/unexpected-mash"
echo 'The release fixture must never run the installed Mash CLI.' >&2
exit 1
MASH
chmod 755 "$scratch/bin/mash"
export PATH="$scratch/bin:$PATH"
export FAKE_GH="$scratch" MASH_GH="$scratch/bin/gh"
export FAKE_QUEUE="$scratch/queue" FAKE_QUEUE_REMOTE="$scratch/remote.git" FAKE_QUEUE_TOOL="$repository/tools/fake-queue-gh.sh"
mkdir -p "$FAKE_QUEUE"
export MASH_RELEASE_POLL=0 MASH_RELEASE_WAIT=2 MASH_QUEUE_ENTER=0 MASH_RELEASE_OUTPUT="$scratch/out"
mark() { mkdir -p "$scratch/runs/$1"; echo "$3" > "$scratch/runs/$1/$2"; }

# A repository of its own holding this checkout's files as they are now,
# committed or not, so the test judges the release configuration being
# changed. It starts a new history: CI's checkout is shallow, and a shallow
# history cannot be pushed to the throwaway remote.
tree="$scratch/mash"
git init --quiet -b main "$tree"
(cd "$repository" && git ls-files --cached --others --exclude-standard -z |
    while IFS= read -r -d '' path; do
        if [[ -f $path || -L $path ]]; then printf '%s\0' "$path"; fi
    done | xargs -0 cp --parents -P -t "$tree")
git -C "$tree" remote add origin "$scratch/remote.git"
git -C "$tree" add -A
git -C "$tree" commit --quiet -m 'Fixture: the checkout under test'
current=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$tree/Cargo.toml")
git -C "$tree" tag --force "v$current" HEAD~0 >/dev/null
printf 'A change since the last release\n' >> "$tree/README.md"
git -C "$tree" commit --quiet -am 'Explain the fixture in the README'
git init --quiet --bare -b main "$scratch/remote.git"
git -C "$tree" push --quiet origin HEAD:refs/heads/main "v$current"
git -C "$tree" fetch --quiet origin
git -C "$tree" checkout --quiet --detach origin/main
base=$(git -C "$tree" rev-parse HEAD)
# A pre-release in progress (X.Y.Z-rc.N) is not a version to count up from.
stable=${current%%-*}
next="${stable%.*}.$(( ${stable##*.} + 1 ))"
release() { (cd "$tree" && bash tools/release.sh "$@") > "$scratch/output" 2>&1; }
remote() { git -C "$scratch/remote.git" rev-parse --verify --quiet "$1"; }

# --- Dry run: the commit, the tag and the notes exist only in a temporary clone. ---
release --dry-run "$next" || fail 'dry run failed'
grep -q "NOTE: ci.yml has not passed" "$scratch/output" || fail 'dry run did not say CI has not passed'
clone=$(sed -n 's/^The clone, .*: //p' "$scratch/output")
[[ $(git -C "$clone" log -1 --format=%s) == "Release $next" ]] || fail 'dry run made no release commit'
[[ $(git -C "$clone" show --name-only --format= HEAD | sort | tr '\n' ' ') == 'Cargo.lock Cargo.toml desktop/src-tauri/Cargo.lock desktop/src-tauri/Cargo.toml ' ]] ||
    fail 'dry run changed other files'
# Every version-inheriting package moved in the lockfile; crates with their own versions did not.
[[ $(git -C "$clone" show --format= HEAD -- Cargo.lock | grep -c "^+version = \"$next\"$") == 11 ]] || fail 'the lockfile bump is not the eleven workspace packages'
grep -qx "version = \"$next\"" "$clone/desktop/src-tauri/Cargo.toml" || fail 'the desktop manifest was not bumped'
grep -A1 '^name = "mash-desktop"$' "$clone/desktop/src-tauri/Cargo.lock" | grep -qx "version = \"$next\"" || fail 'the desktop lockfile was not bumped'
grep -q '^version = "0.1.0"$' "$clone/crates/mash-model/Cargo.toml" || fail 'an independently versioned crate was bumped'
[[ $(git -C "$clone" rev-parse "v$next^{commit}") == "$(git -C "$clone" rev-parse HEAD)" ]] || fail 'dry run did not tag the release commit'
notes=$(sed -n 's/^Notes draft: //p' "$scratch/output")
grep -q "^## What's new in $next$" "$notes" && grep -q '^Mash searches the chats' "$notes" || fail 'the notes draft lacks the standard opening'
grep -q -- '- Explain the fixture in the README' "$notes" || fail 'the notes draft lacks the commit since the last release'
grep -q "compare/v$current...v$next" "$notes" || fail 'the notes draft lacks the changelog link'
[[ $(git -C "$tree" rev-parse HEAD) == "$base" && -z $(git -C "$tree" status --porcelain) ]] || fail 'dry run changed the checkout'
[[ $(remote main) == "$base" ]] && ! remote "refs/tags/v$next" >/dev/null || fail 'dry run pushed something'
! grep -q 'run download' "$scratch/calls" || fail 'dry run downloaded an artifact'
rm -rf "$(dirname "$clone")"

# --- Refusals: nothing is committed or pushed. ---
refused 'unvalidated commit' 'ci.yml has not passed' release "$next"
mark ci.yml "$base" 'completed success 1'
refused 'Windows not validated' 'windows.yml has not passed' release "$next"
mark windows.yml "$base" 'completed failure 2'
refused 'Windows failed' 'windows.yml has not passed' release "$next"
mark windows.yml "$base" 'completed success 2'
touch "$tree/stray"
refused 'dirty checkout' 'uncommitted or untracked' release "$next"
rm "$tree/stray"
refused 'older version' 'older than the current' release 0.0.1
refused 'same version' 'already' release "$current"
refused 'malformed version' 'usage|tools/release.sh' release "v$next"
git -C "$tree" checkout --quiet --detach HEAD~1
refused 'not origin/main' 'not at origin/main' release "$next"
git -C "$tree" checkout --quiet --detach origin/main
# A service contract kept for this protocol that is not the one being released.
protocol=$(sed -n 's/^pub const PROTOCOL: u32 = \([0-9][0-9]*\);$/\1/p' "$tree/crates/mash-model/src/service_protocol.rs")
echo '{}' > "$tree/crates/mash-server/compatibility/protocol-$protocol.json"
git -C "$tree" commit --quiet -am 'Fixture: a stale protocol contract'
stale=$(git -C "$tree" rev-parse HEAD)
git -C "$scratch/remote.git" fetch --quiet "$tree" "$stale"
git -C "$scratch/remote.git" update-ref refs/heads/main "$stale"
git -C "$tree" fetch --quiet origin
mark ci.yml "$stale" 'completed success 1'
mark windows.yml "$stale" 'completed success 2'
refused 'stale protocol contract' 'is not the service contract this release ships' release "$next"
git -C "$scratch/remote.git" update-ref refs/heads/main "$base"
git -C "$tree" fetch --quiet origin
git -C "$tree" checkout --quiet --detach origin/main
[[ $(remote main) == "$base" && $(git -C "$tree" rev-parse HEAD) == "$base" ]] || fail 'a refused release changed something'

# --- The merge queue rejects the bump: main is untouched, and --resume queues it again. ---
echo reject > "$FAKE_QUEUE/verdict"
refused 'the queue rejects the bump' "release commit is not on main.*--resume $next" release "$next"
grep -q 'ci / required  https://' "$scratch/output" || fail 'the rejection does not name the failed check'
local_bump=$(git -C "$tree" rev-parse HEAD)
[[ $(git -C "$tree" log -1 --format=%s) == "Release $next" && $(remote main) == "$base" ]] || fail 'a rejected release commit reached main'
[[ $(remote "refs/heads/release/v$next") == "$local_bump" ]] || fail 'the release commit was not pushed as release/vX.Y.Z'
[[ $(cat "$FAKE_QUEUE/prs/1/title") == "Release $next" ]] || fail 'the pull request is not titled after the release commit'
echo merge > "$FAKE_QUEUE/verdict"

# --- Resumed: the queue merges a rebased copy, and the release stops while CI runs on it. ---
refused 'CI still running on the bump' "ci.yml has not finished.*--resume $next" release --resume "$next"
bump=$(git -C "$tree" rev-parse HEAD)
[[ $(git -C "$tree" log -1 --format=%s) == "Release $next" && $(remote main) == "$bump" ]] || fail 'the checkout is not at the release commit main got'
[[ $bump != "$local_bump" ]] || fail 'the fake queue kept the commit name, unlike a rebase merge'
[[ $(find "$FAKE_QUEUE/prs" -mindepth 1 -maxdepth 1 | wc -l) == 1 ]] || fail 'resuming opened a second pull request'
! remote "refs/heads/release/v$next" >/dev/null || fail 'the merged release branch was left on the remote'
! remote "refs/tags/v$next" >/dev/null || fail 'the tag was pushed before CI passed on the bump'
! git -C "$tree" rev-parse --verify --quiet "refs/tags/v$next" >/dev/null || fail 'the tag was made before CI passed on the bump'
refused 'second run without --resume' 'continue with --resume' release "$next"
mark ci.yml "$bump" 'completed failure 3'
refused 'CI failed on the bump' "ci.yml did not pass.*--resume $next" release --resume "$next"
! remote "refs/tags/v$next" >/dev/null || fail 'the tag was pushed although CI failed'
mark ci.yml "$bump" 'completed success 3'
mark windows.yml "$bump" 'completed success 4'
refused 'release workflow still running' "release.yml has not finished.*--resume $next" release --resume "$next"
[[ $(remote "refs/tags/v$next^{commit}") == "$bump" ]] || fail 'the tag was not pushed after CI passed'
mark release.yml "$bump" 'completed success 5'
release --resume "$next" || fail 'the resumed release failed'
# The Scoop manifest follows the release commit onto main through the queue.
[[ $(remote main~1) == "$bump" && $(git -C "$scratch/remote.git" log -1 --format=%s main) == "Scoop: mash v$next" ]] || fail 'main is not the release commit and then the Scoop manifest'
[[ $(git -C "$scratch/remote.git" show --name-only --format= main) == bucket/mash.json ]] || fail 'the Scoop commit changed something else'
git -C "$scratch/remote.git" show main:bucket/mash.json | grep -q "\"version\": \"$next\"" || fail 'the Scoop manifest is not at the new version'
git -C "$scratch/remote.git" show main:bucket/mash.json | grep -q "\"hash\": \"0*7\"" || fail 'the Scoop manifest lacks the published checksums'
grep -q "Scoop: The bucket on main is at $next" "$scratch/output" || fail 'the release does not say the bucket was updated'
scoop=$(remote main)
grep -q "gh release edit v$next --repo mashhq/mash --notes-file $scratch/out/v$next-notes.md" "$scratch/output" || fail 'no command to publish the notes'
grep -q -- '- Explain the fixture in the README' "$scratch/out/v$next-notes.md" || fail 'no notes draft'
for package in MashHQ.Mash MashHQ.Mash.CLI; do
    [[ -f "$scratch/out/v$next-winget-manifests/$package/$package.yaml" ]] || fail "no winget manifests for $package"
    grep -q "wingetcreate submit v$next-winget-manifests.$package\$" "$scratch/output" || fail "no winget steps for $package"
done
grep -q "manifests/m/MashHQ/Mash/CLI/$next/ " "$scratch/output" || fail 'no winget-pkgs path for the command-line package'
grep -q 'run download 5 ' "$scratch/calls" || fail 'the winget manifests did not come from the release run'
! grep -q 'release edit\|release create' "$scratch/calls" || fail 'the script published notes itself'
refused 'released twice' 'already exists' release "$next"

# --- A resume from a tree left elsewhere finds the release commit on main. ---
git -C "$tree" checkout --quiet --detach "$base"
release --resume "$next" || fail 'resuming from another commit failed'
[[ $(git -C "$tree" rev-parse HEAD) == "$bump" ]] || fail 'resuming did not move to the release commit on main'
[[ $(remote main) == "$scoop" ]] || fail 'resuming landed the Scoop manifest twice'

# --- --direct: the bump goes straight to main under its own name, with no pull request. ---
after="${next%.*}.$(( ${next##*.} + 1 ))"
git -C "$tree" fetch --quiet origin
git -C "$tree" checkout --quiet --detach origin/main
mark ci.yml "$scoop" 'completed success 6'
mark windows.yml "$scoop" 'completed success 7'
refused 'CI still running on the direct bump' "ci.yml has not finished.*--resume $after" release --direct "$after"
[[ $(remote main) == "$(git -C "$tree" rev-parse HEAD)" && $(git -C "$tree" log -1 --format=%s) == "Release $after" ]] || fail '--direct did not push the release commit to main'
[[ $(find "$FAKE_QUEUE/prs" -mindepth 1 -maxdepth 1 | wc -l) == 2 ]] || fail '--direct opened a pull request'

# --- A pre-release is tagged and published like any release, and no package channel follows it. ---
direct=$(remote main)
candidate="${after%.*}.$(( ${after##*.} + 1 ))-rc.1"
mark ci.yml "$direct" 'completed success 8'
mark windows.yml "$direct" 'completed success 9'
refused 'CI still running on the pre-release bump' "ci.yml has not finished.*--resume $candidate" release --direct "$candidate"
early=$(remote main)
[[ $(git -C "$scratch/remote.git" log -1 --format=%s main) == "Release $candidate" ]] || fail 'the pre-release bump is not on main'
mark ci.yml "$early" 'completed success 10'
mark windows.yml "$early" 'completed success 11'
mark release.yml "$early" 'completed success 12'
release --resume "$candidate" || fail 'the pre-release failed'
[[ $(remote "refs/tags/v$candidate^{commit}") == "$early" ]] || fail 'the pre-release was not tagged'
[[ $(remote main) == "$early" ]] || fail 'a pre-release moved the Scoop bucket'
grep -q 'Scoop: A pre-release leaves the bucket on main alone' "$scratch/output" || fail 'the pre-release does not say the bucket was left alone'
grep -q 'winget. Nothing to submit: a pre-release' "$scratch/output" || fail 'the pre-release still asks for a winget submission'
[[ ! -e "$scratch/out/v$candidate-winget-manifests" ]] || fail 'a pre-release downloaded winget manifests'

# --- The release follows its own pre-release, and an earlier version is still refused. ---
final=${candidate%%-*}
release --dry-run "$final" || fail "a release after its own pre-release ($candidate) was refused"
refused 'a pre-release older than the current one' 'is older than the current' release --dry-run "$final-rc.0"
refused 'a release older than the current pre-release' 'is older than the current' release --dry-run "$after"
# --- A release after the plugin changed raises the plugin's version once, in all four places. ---
plugin_before=$(sed -n 's/^  "version": "\(.*\)",$/\1/p' "$tree/plugins/mash/.claude-plugin/plugin.json")
plugin_after="${plugin_before%.*}.$(( ${plugin_before##*.} + 1 ))"
git -C "$tree" fetch --quiet origin
git -C "$tree" checkout --quiet --detach origin/main
printf '\nA change to the plugin since the last release.\n' >> "$tree/plugins/mash/skills/history/SKILL.md"
git -C "$tree" commit --quiet -am 'Fixture: change the plugin'
git -C "$tree" push --quiet origin HEAD:refs/heads/main
git -C "$tree" fetch --quiet origin
release --dry-run "$final" || fail 'dry run after a plugin change failed'
clone=$(sed -n 's/^The clone, .*: //p' "$scratch/output")
[[ $(git -C "$clone" show --name-only --format= HEAD | sort | tr '\n' ' ') == "Cargo.lock Cargo.toml desktop/src-tauri/Cargo.lock desktop/src-tauri/Cargo.toml $(printf '%s\n' plugins/mash/.claude-plugin/plugin.json plugins/mash/.codex-plugin/plugin.json plugins/mash/.github/plugin/plugin.json plugins/mash/skills/history/contract.json | sort | tr '\n' ' ')" ]] ||
    fail "the release after a plugin change did not raise the plugin version alone: $(git -C "$clone" show --name-only --format= HEAD | tr '\n' ' ')"
for manifest in .claude-plugin/plugin.json .codex-plugin/plugin.json .github/plugin/plugin.json; do
    grep -qx "  \"version\": \"$plugin_after\"," "$clone/plugins/mash/$manifest" || fail "$manifest is not at $plugin_after"
done
grep -qx "  \"plugin_version\": \"$plugin_after\"" "$clone/plugins/mash/skills/history/contract.json" || fail "the history skill's stamp is not at $plugin_after"
grep -q "the plugin goes from $plugin_before to $plugin_after" "$scratch/output" || fail 'the release does not say it raised the plugin version'
rm -rf "$(dirname "$clone")"

[[ ! -e "$scratch/unexpected-mash" ]] || fail 'the release draft ran Mash instead of quoting its command'
echo 'Release script: dry run, refusals, merge queue, CI-gated tag, resume, notes draft, winget steps, the Scoop manifest, --direct, a pre-release, the release after it and the plugin version passed (throwaway remote, fake gh).'

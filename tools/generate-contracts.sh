#!/usr/bin/env bash
# Rewrites the contract files that are generated from Rust definitions, so a
# branch never has to merge them by hand. `tools/worktree.sh land` runs it
# after its rebase for the generated files both the branch and main changed.
#
#   tools/generate-contracts.sh [FILE...]   rewrite the named generated files
#                                           (every one when none is named)
#   tools/generate-contracts.sh --list      print the generated files, one per line
#
# The files, and what writes each:
#   plugins/mash/skills/history/SKILL.md, .../contract.json
#                       tools/generate-history-skill.sh
#   docs/tools.md       mash-mcp's tool_reference_is_current, MASH_WRITE_TOOL_REFERENCE=1
#   dashboard/openapi.json, dashboard/src/lib/contract.ts
#                       mash-dash's committed_contract_matches_the_routes,
#                       MASH_WRITE_CONTRACT=1, then openapi-typescript (pnpm contract)
#   docs/internal/shared-server-openapi.json
#                       mash-server's committed_server_contract_matches_the_routes,
#                       MASH_WRITE_CONTRACT=1
# crates/mash-server/compatibility/protocol-N.json is not among them: it is
# the contract the latest release promised, written before a release, and
# rewriting it from the current routes would leave nothing to compare with.
#
# Rust builds go into the checkout's own target (tools/target-dir.sh, or
# CARGO_TARGET_DIR) through agent-test when it is installed, as pre-push does.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
generated=(
    plugins/mash/skills/history/SKILL.md
    plugins/mash/skills/history/contract.json
    docs/tools.md
    dashboard/openapi.json
    dashboard/src/lib/contract.ts
    docs/internal/shared-server-openapi.json
)
if [[ ${1:-} == --list ]]; then
    printf '%s\n' "${generated[@]}"
    exit 0
fi
[[ $# -gt 0 ]] || set -- "${generated[@]}"
history=no tools=no dashboard=no server=no
for file in "$@"; do
    case "$file" in
        plugins/mash/skills/history/SKILL.md | plugins/mash/skills/history/contract.json) history=yes ;;
        docs/tools.md) tools=yes ;;
        dashboard/openapi.json | dashboard/src/lib/contract.ts) dashboard=yes ;;
        docs/internal/shared-server-openapi.json) server=yes ;;
        *) echo "generate-contracts: $file is not a generated contract file (see --list)" >&2; exit 2 ;;
    esac
done

export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-${DEV_TARGET_DIR:-$(bash tools/target-dir.sh)}}
temporary=${DEV_TMPDIR:-$(sed -n "s/^DEV_TMPDIR := env('DEV_TMPDIR', '\(.*\)')$/\1/p" justfile 2> /dev/null)}
[[ -n $temporary && -d $temporary ]] || temporary=${TMPDIR:-/tmp}
export TMPDIR=$temporary CARGO_INCREMENTAL=1 RUSTC_WRAPPER=
launcher=()
[[ ! -x $HOME/.local/bin/agent-test ]] || launcher=("$HOME/.local/bin/agent-test")
say() { printf 'generate-contracts: %s\n' "$*" >&2; }
# write PACKAGE TEST VARIABLE [SETTING...]: run the test that rewrites its committed file.
write() {
    say "writing through $1's $2"
    env "$3=1" "${@:4}" "${launcher[@]}" cargo test-clif --locked -p "$1" --lib -E "test($2)" --no-tests fail > /dev/null
}
# The server's contract test links with mold where it is installed, as
# pre-push builds it, so the two share one cache.
server_linker=()
! command -v mold > /dev/null || server_linker=(CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS='-C link-arg=-fuse-ld=mold')

if [[ $history == yes ]]; then
    say 'writing the history skill'
    "${launcher[@]}" bash tools/generate-history-skill.sh
fi
[[ $tools == no ]] || write mash-mcp tool_reference_is_current MASH_WRITE_TOOL_REFERENCE
[[ $server == no ]] || write mash-server committed_server_contract_matches_the_routes MASH_WRITE_CONTRACT "${server_linker[@]}"
if [[ $dashboard == yes ]]; then
    write mash-dash committed_contract_matches_the_routes MASH_WRITE_CONTRACT
    # pnpm contract, from this checkout's node_modules or the main checkout's.
    main_checkout=$(git worktree list --porcelain | sed -n '1s/^worktree //p')
    generator=''
    for modules in dashboard/node_modules "$main_checkout/dashboard/node_modules"; do
        [[ ! -x $modules/.bin/openapi-typescript ]] || { generator=$modules/.bin/openapi-typescript; break; }
    done
    [[ -n $generator ]] || { say 'dashboard/node_modules is missing; run pnpm install --frozen-lockfile in dashboard/'; exit 1; }
    [[ $generator == /* ]] || generator=$PWD/$generator
    say 'writing dashboard/src/lib/contract.ts'
    (cd dashboard && "$generator" openapi.json -o src/lib/contract.ts > /dev/null)
fi

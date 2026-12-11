#!/usr/bin/env bash
# Prints the Cargo target directory for a checkout of Mash: the one the
# justfile's DEV_TARGET_DIR, tools/pre-push.sh and `tools/worktree.sh land`
# build into unless told otherwise.
#
#   tools/target-dir.sh [CHECKOUT]       CHECKOUT defaults to the one holding this script
#   tools/target-dir.sh --worktree NAME  the target of worktree NAME, which may be gone
#
# The main checkout builds into ROOT/integrated. A linked worktree builds into
# ROOT/NAME, NAME being its directory's name (../mash-worktrees/NAME), so
# worktrees never read each other's compiled crates: Cargo decides what to
# rebuild from file times and fingerprints, and a target shared by checkouts
# of different commits served one checkout's crates to another. A worktree's
# own target is removed with it by `tools/worktree.sh done`.
#
# ROOT is MASH_TARGET_ROOT, by default Xenia's /home/james/scratch/achi-targets.
set -euo pipefail

root=${MASH_TARGET_ROOT:-/home/james/scratch/achi-targets}
# Never the main checkout's directory, whatever the worktree is called.
worktree_target() {
    local name=$1
    [[ $name != integrated ]] || name=integrated-worktree
    printf '%s/%s\n' "$root" "$name"
}
if [[ ${1:-} == --worktree ]]; then
    [[ $# -eq 2 && -n $2 && $2 != */* ]] || { echo 'usage: target-dir.sh [CHECKOUT | --worktree NAME]' >&2; exit 2; }
    worktree_target "$2"
    exit
fi
checkout=${1:-$(dirname "${BASH_SOURCE[0]}")/..}
if top=$(git -C "$checkout" rev-parse --path-format=absolute --show-toplevel 2> /dev/null); then
    own=$(git -C "$checkout" rev-parse --path-format=absolute --git-dir)
    common=$(git -C "$checkout" rev-parse --path-format=absolute --git-common-dir)
    # A linked worktree has a Git directory of its own inside the common one.
    if [[ $own != "$common" ]]; then
        worktree_target "$(basename "$top")"
        exit
    fi
fi
printf '%s/integrated\n' "$root"

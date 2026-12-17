#!/usr/bin/env bash
# No network or service access: rejected revisions must never reach deployment.
set -euo pipefail
repository=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
scratch=$(mktemp -d "${TMPDIR:?}/deploy-revision.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT
git -C "$scratch" init -q
commit() { git -C "$scratch" -c user.name=test -c user.email=test@example.invalid commit -q --allow-empty -m "$1"; }
commit landed
landed=$(git -C "$scratch" rev-parse HEAD)
git -C "$scratch" update-ref refs/remotes/origin/main "$landed"
check() { bash "$repository/tools/deploy-revision.sh" "$scratch" "$1"; }
reject() {
    if check "$1" > "$scratch.log" 2>&1; then
        echo "Accepted invalid revision: $1" >&2; exit 1
    fi
    grep -q 'Deployment refused:' "$scratch.log"
    rm "$scratch.log"
}
check "$landed"
reject "${landed:0:8}"
reject main
reject 0000000000000000000000000000000000000000
blob=$(printf fixture | git -C "$scratch" hash-object -w --stdin)
reject "$blob"
commit unlanded
unlanded=$(git -C "$scratch" rev-parse HEAD)
reject "$unlanded"
reject "$landed"
git -C "$scratch" checkout -q --detach "$landed"
printf local > "$scratch/untracked"
reject "$landed"
rm "$scratch/untracked"
check "$landed"
echo 'Deployment revision checks passed.'

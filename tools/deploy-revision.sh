#!/usr/bin/env bash
# Validate before inventory access, artifact polling, or installation. Deployment
# runs from a prepared checkout; this check never switches or cleans that tree.
set -euo pipefail
[[ $# == 2 ]] || { echo 'usage: deploy-revision.sh CHECKOUT FULL_SHA' >&2; exit 2; }
repository=$1
revision=$2
refuse() { echo "Deployment refused: $1" >&2; exit 2; }
[[ $revision =~ ^[0-9a-f]{40}$ ]] || refuse 'use a full 40-character lowercase commit SHA.'
resolved=$(git -C "$repository" rev-parse --verify "$revision^{commit}" 2>/dev/null) ||
    refuse 'unknown commit; fetch it and prepare a deployment checkout first.'
[[ $resolved == "$revision" ]] || refuse 'the revision must identify a commit directly.'
[[ $(git -C "$repository" rev-parse HEAD) == "$revision" ]] ||
    refuse 'the deployment checkout is not at the requested commit.'
git -C "$repository" merge-base --is-ancestor "$revision" refs/remotes/origin/main ||
    refuse 'the requested commit has not landed on origin/main.'
[[ -z $(git -C "$repository" status --porcelain --untracked-files=normal) ]] ||
    refuse 'the deployment checkout has local changes.'

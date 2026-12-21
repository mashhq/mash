#!/usr/bin/env bash
# Squawk checks new SQLx migrations, including untracked files during development.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
if (( $# > 1 )); then
    echo 'Usage: lint-postgres-migrations.sh [base-revision]' >&2
    exit 2
fi
base=${1:-$(git merge-base HEAD origin/main)}
pattern=':(glob)crates/mash-history/migrations/*.sql'
added=$(git diff --name-only --diff-filter=A "$base" -- "$pattern")
untracked=$(git ls-files --others --exclude-standard -- "$pattern")
transactional=()
standalone=()
while IFS= read -r path; do
    [[ -n $path ]] || continue
    # SQLx applies each migration inside a transaction unless the file
    # starts with this exact directive.
    if [[ $(head -n 1 "$path") == '-- no-transaction'* ]]; then
        standalone+=("$path")
    else
        transactional+=("$path")
    fi
done <<< "$added"$'\n'"$untracked"

if (( ${#transactional[@]} + ${#standalone[@]} == 0 )); then
    echo 'Squawk: no new PostgreSQL migrations.'
    exit 0
fi

lint() {
    npm exec --yes --package=squawk-cli@2.75.0 -- squawk check --reporter gcc --pg-version 19.0 "$@"
}
status=0
for path in "${transactional[@]}"; do
    # Squawk can infer that a standalone concurrent index runs outside a
    # transaction. Model SQLx's explicit wrapper even for single statements.
    { printf 'BEGIN;'; cat -- "$path"; printf '\nCOMMIT;\n'; } \
        | lint --stdin-filepath "$path" || status=1
done
if (( ${#standalone[@]} )); then
    lint --no-assume-in-transaction "${standalone[@]}" || status=1
fi
exit "$status"

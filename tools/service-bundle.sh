#!/usr/bin/env bash
# Packs the Mash service bundle a release publishes: the Compose file, the
# server's starter configuration, the database's first-start scripts and
# install.sh, in one archive a person unpacks and runs without this
# repository. The bundle builds nothing: install.sh names the release's
# published images.
#
#   tools/service-bundle.sh VERSION OUTPUT_DIRECTORY
#
# Writes OUTPUT_DIRECTORY/mash-service.tar.gz, which unpacks to mash-service/.
# The name carries no version so that releases/latest/download/ always has
# the newest; the bundle's VERSION file says which release it is.
set -euo pipefail

[[ $# == 2 ]] || {
    sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d; s/^# \{0,1\}//' >&2
    exit 2
}
version=$1
output=$2
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+([-.][0-9A-Za-z.]+)?$ ]] || {
    echo "service-bundle: not a release version: $version" >&2
    exit 1
}
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
source=$root/deployment/compose
staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
bundle=$staging/mash-service
mkdir "$bundle"
# Everything the service needs at run time, and nothing used only to build.
for file in compose.yaml retire-insights.yaml server.toml postgres-init.sh install.sh; do
    cp "$source/$file" "$bundle/$file"
done
cp "$root/crates/mash-server/src/insights/analysis/THIRD_PARTY_NOTICES.txt" "$bundle/THIRD_PARTY_NOTICES.txt"
printf '%s\n' "$version" > "$bundle/VERSION"
# The full guide stays with the repository, at the release's own tag.
cat > "$bundle/README.md" << README
# Mash service $version

This directory runs the Mash service with Docker Compose: the Mash server,
PostgreSQL and Qdrant. Insights is built into the Mash server.

    ./install.sh --check    see whether this computer can run it
    ./install.sh            install it, or upgrade to this release

The first run writes \`.env\` with generated credentials and starts the
service on http://127.0.0.1:8787. To upgrade, unpack a newer bundle over this
directory and run \`./install.sh\` again: it keeps \`.env\` and your data.

Use \`docker compose ps\` for health and \`docker compose logs mash\` for
errors. \`docker compose down\` stops the service and keeps your data.

Connecting other computers, backups, restores and the settings in
\`server.toml\` are covered in the full guide:
https://github.com/mashhq/mash/blob/v$version/deployment/compose/README.md
README
chmod 755 "$bundle/install.sh" "$bundle/postgres-init.sh"
mkdir -p "$output"
# The same bytes for the same inputs: fixed order, owner and time.
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime='2020-01-01 00:00:00Z' \
    -C "$staging" -cf - mash-service | gzip -n > "$output/mash-service.tar.gz"
echo "$output/mash-service.tar.gz"

#!/usr/bin/env bash
# Installs or upgrades the Mash service on this computer with Docker Compose:
# the Mash server with built-in Insights, PostgreSQL and Qdrant.
#
#   ./install.sh            install, or upgrade to this bundle's release
#   ./install.sh --check    only check this computer; change nothing
#
# Run it from the unpacked service bundle. The first run writes .env with
# freshly generated credentials (mode 600), downloads this release's images
# and starts the service on 127.0.0.1:8787. Run again from a newer bundle unpacked
# over this directory, it keeps .env and every data volume and moves the
# service to that release. It never deletes data: `docker compose down
# --volumes` is the only thing that does, and this script never runs it.
set -euo pipefail

usage() {
    sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d; s/^# \{0,1\}//' >&2
    exit 2
}
say() { printf '%s\n' "$*"; }
die() {
    printf 'install: %s\n' "$*" >&2
    exit 1
}

check_only=no
case ${1:-} in
    '') ;;
    --check) check_only=yes ;;
    *) usage ;;
esac
[[ $# -le 1 ]] || usage

cd "$(dirname "${BASH_SOURCE[0]}")"
[[ -f compose.yaml && -f server.toml && -f VERSION ]] ||
    die 'run this from the unpacked Mash service bundle (compose.yaml, server.toml and VERSION beside it)'
version=$(tr -d '[:space:]' < VERSION)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+([-.][0-9A-Za-z.]+)?$ ]] || die "VERSION does not hold a release version: $version"
registry=${MASH_IMAGE_REGISTRY:-ghcr.io/mashhq}

# What this computer needs before anything is changed.
command -v docker > /dev/null || die 'Docker is not installed. Install Docker with Compose first: https://docs.docker.com/get-docker/'
docker compose version > /dev/null 2>&1 ||
    die 'Docker Compose v2 is not available as "docker compose". Install the Compose plugin: https://docs.docker.com/compose/install/'
docker info > /dev/null 2>&1 ||
    die 'Docker is installed but not answering. Start Docker, or add your user to the docker group, then run this again.'
architecture=$(docker info --format '{{.Architecture}}')
case $architecture in
    x86_64 | amd64 | aarch64 | arm64) ;;
    *) die "the service's images are built for x86-64 and ARM64; Docker here reports $architecture" ;;
esac
# The three service containers may use up to 2 GiB each. Less memory still starts, but
# large histories and Insights analyses can then be stopped by Docker.
memory=$(docker info --format '{{.MemTotal}}')
if [[ $memory =~ ^[0-9]+$ ]] && ((memory < 6 * 1024 * 1024 * 1024)); then
    say "Note: Docker has $((memory / 1024 / 1024)) MiB of memory. The service is sized for 8 GiB; with less, large analyses may be stopped."
fi
free=$(df -Pk . | awk 'NR == 2 { print $4 }')
if [[ $free =~ ^[0-9]+$ ]] && ((free < 8 * 1024 * 1024)); then
    say "Note: only $((free / 1024)) MiB of disk is free here. The images need about 2.5 GB, and your history is stored besides."
fi
if [[ $check_only == yes ]]; then
    say "This computer can run the Mash service $version."
    exit 0
fi

command -v openssl > /dev/null || die 'openssl is needed to generate credentials'
umask 077
# Each credential is generated once and kept: a later run changes none of
# them, because the database and the machines already hold these values.
setting() {
    [[ -f .env ]] || return 0
    sed -n "s/^$1=//p" .env | tail -n 1
}
keep() {
    local name=$1 fallback=$2 current
    current=$(setting "$name")
    printf '%s=%s\n' "$name" "${current:-$fallback}"
}
first_install=no
[[ -f .env ]] || first_install=yes
# A release through 0.4 kept history in TimescaleDB, in volumes this release
# does not read. Its settings name that database's image.
new_database=no
case $(setting MASH_POSTGRES_IMAGE) in *mash-postgres* | *timescaledb*) new_database=yes ;; esac
{
    say "# Written by install.sh for Mash $version. Keep this file private."
    # The images always follow the bundle, which is how an upgrade happens;
    # an image named in the environment wins, for a private registry or a test.
    say "MASH_SERVER_IMAGE=${MASH_SERVER_IMAGE:-$registry/mash-server:$version}"
    # compose.yaml pins stock PostgreSQL.
    [[ -z ${MASH_POSTGRES_IMAGE:-} ]] || say "MASH_POSTGRES_IMAGE=$MASH_POSTGRES_IMAGE"
    for name in MASH_POSTGRES_PASSWORD MASH_ANALYTICS_POSTGRES_PASSWORD MASH_QDRANT_KEY MASH_NODE_TOKEN; do
        keep "$name" "$(openssl rand -hex 32)"
    done
    keep MASH_BIND_ADDRESS 127.0.0.1
    keep MASH_PORT 8787
    # Keep configured model and decision service keys. An environment
    # variable takes precedence over the stored value.
    annotation_key=${MASH_ANNOTATION_KEY:-$(setting MASH_ANNOTATION_KEY)}
    [[ -z $annotation_key ]] || say "MASH_ANNOTATION_KEY=$annotation_key"
    decisions_key=${MASH_DECISIONS_KEY:-$(setting MASH_DECISIONS_KEY)}
    [[ -z $decisions_key ]] || say "MASH_DECISIONS_KEY=$decisions_key"
    # Changes with server.toml, so Compose recreates the server to read it.
    say "MASH_SERVER_REVISION=$(openssl dgst -sha256 -r server.toml | cut -c1-16)"
    # The directory `mash models install` filled, which the server reads
    # (search by meaning and topics); ./models beside this script otherwise.
    models=${MASH_MODELS_DIR:-$(setting MASH_MODELS_DIR)}
    [[ -z $models ]] || say "MASH_MODELS_DIR=$models"
} > .env.next
mv -f .env.next .env
chmod 600 .env
# Mounted read-only into the server; empty until models are installed.
mkdir -p "${models:-models}"

# Compose pulls the images this release names when they are not here yet.
say "Starting Mash $version. The first start downloads its images, about 0.6 GB..."
# Private reports used to belong to the separate runtime's UID 10002. Both
# writers now use UID 10001. A failed/interrupted handoff leaves them stopped;
# rerunning resumes it without changing report bytes or permissions.
docker compose --file compose.yaml --file retire-insights.yaml --profile maintenance stop mash insights
docker compose --file compose.yaml --file retire-insights.yaml --profile maintenance rm --force insights
docker compose --profile maintenance run --rm --no-deps insights-ownership
# Explicit services prevent an inherited COMPOSE_PROFILES from starting the
# privileged maintenance job beside an active report writer.
docker compose up --detach --wait --wait-timeout 900 --remove-orphans postgres qdrant mash

rm -f timescaledb-init.sql
if [[ $new_database == yes ]]; then
    say ''
    say "This release keeps history in a new PostgreSQL database, which starts empty."
    say "The history the earlier release held is untouched in its own volumes (postgres and"
    say "qdrant of this Compose project), which this release does not read. Have each"
    say "computer run 'mash index' again. To bring saved notes across, or to remove the old"
    say "volumes, see https://getmash.io/upgrades/#upgrade-from-mash-04"
fi
address=$(setting MASH_BIND_ADDRESS):$(setting MASH_PORT)
say ''
if [[ $first_install == yes ]]; then
    say "Mash $version is running at http://$address"
else
    say "Mash is now running $version at http://$address"
fi
say 'Mash Insights is built into the Mash server.'
cat << NEXT

To connect this computer, put the machine's token where Mash can read it and
run setup:

    export MASH_NODE_TOKEN=\$(sed -n 's/^MASH_NODE_TOKEN=//p' "$PWD/.env")
    mash init

When asked, enter the address http://$address, the group "personal", the
machine "desktop" and the token variable MASH_NODE_TOKEN.

Your credentials are in $PWD/.env. Back that file up with your data.
NEXT

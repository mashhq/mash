#!/bin/sh
set -eu
# Keep enrollment and status files beside the configuration on persistent disk.
cp /etc/mash/server.toml /var/lib/mash/server.toml
exec mash-server --server-config /var/lib/mash/server.toml "$@"

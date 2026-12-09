#!/bin/sh
set -eu
# Keep enrollment and status files beside the configuration on persistent disk.
# Without the Insights runtime (its Compose profile off, MASH_INSIGHTS_URL
# empty) the server is configured with none, as a service without containers
# is before `mash insights install`.
if [ -n "${MASH_INSIGHTS_URL:-}" ]; then
    cp /etc/mash/server.toml /var/lib/mash/server.toml
else
    grep -v '^insights_url_env[[:space:]]*=' /etc/mash/server.toml > /var/lib/mash/server.toml
fi
exec mash-server --server-config /var/lib/mash/server.toml "$@"

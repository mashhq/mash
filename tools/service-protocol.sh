#!/usr/bin/env bash
# Prints the client-service protocol this checkout speaks, read from its one
# definition, for scripts that call the Mash service with curl: every route
# but the readiness probe refuses a request without `x-mash-protocol`.
set -euo pipefail
source=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/crates/mash-model/src/service_protocol.rs
protocol=$(sed -n 's/^pub const PROTOCOL: u32 = \([0-9][0-9]*\);$/\1/p' "$source")
[[ $protocol =~ ^[0-9]+$ ]] || { echo "No PROTOCOL in $source" >&2; exit 1; }
printf '%s\n' "$protocol"

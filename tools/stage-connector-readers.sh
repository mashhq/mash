#!/usr/bin/env bash
# Install the reader manifest and executable into a package staging directory.
set -euo pipefail
[[ $# == 2 ]] || { echo 'usage: stage-connector-readers.sh EXECUTABLE DIRECTORY' >&2; exit 2; }
repository=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
mkdir -p "$2"
install -m 0755 "$1" "$2/"
install -m 0644 "$repository/packaging/connectors/agent-readers/connectors.toml" "$2/"

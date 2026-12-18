#!/usr/bin/env bash
# Install the reader manifest and executable into a package staging directory.
set -euo pipefail
if [[ $# == 1 ]]; then
    profile=$1
    executable="$profile/mash-agent-connector"
    [[ ! -f "$executable.exe" ]] || executable="$executable.exe"
    set -- "$executable" "$profile/connectors/agent-readers"
fi
[[ $# == 2 ]] || { echo 'usage: stage-connector-readers.sh PROFILE_DIRECTORY | EXECUTABLE DIRECTORY' >&2; exit 2; }
repository=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
mkdir -p "$2"
install -m 0755 "$1" "$2/"
install -m 0644 "$repository/packaging/connectors/agent-readers/connectors.toml" "$2/"

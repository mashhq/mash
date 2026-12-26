#!/usr/bin/env bash
# Install the reader manifest and executables into a package staging directory.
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
# The agent connectors run the Python readers, staged as one
# self-contained executable beside the Rust one (which now serves only
# the legacy inbox). Scratch checkouts that carry no connector-sdk -
# the dev-build shell test stages one - skip the Python readers with a
# note; every real build tree has the SDK.
if [[ -f "$repository/connector-sdk/pyproject.toml" ]]; then
    python3 "$repository/tools/build-connector-python.py" "$2/mash-agent-connector-py"
else
    echo 'stage-connector-readers: no connector-sdk in this tree; Python readers not staged' >&2
fi

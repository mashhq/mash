#!/usr/bin/env bash
# Stage the agent-reader package: the connector manifest plus the Python
# readers as one self-contained executable. The Rust connector binary is
# gone; the Python readers are the only readers.
#   --profile PROFILE_DIR   stage into PROFILE_DIR/connectors/agent-readers
#   --into DIRECTORY        stage into DIRECTORY
#   --copy SOURCE DEST      copy a previously staged package into DEST
set -euo pipefail
repository=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
case "${1:-}" in
    --profile)
        [[ $# == 2 ]] || { echo "usage: stage-connector-readers.sh --profile PROFILE_DIR" >&2; exit 2; }
        exec "$0" --into "$2/connectors/agent-readers"
        ;;
    --into)
        [[ $# == 2 ]] || { echo "usage: stage-connector-readers.sh --into DIRECTORY" >&2; exit 2; }
        mkdir -p "$2"
        install -m 0644 "$repository/packaging/connectors/agent-readers/connectors.toml" "$2/"
        # Scratch checkouts that carry no connector-sdk - the dev-build
        # shell test stages one - skip the Python readers with a note;
        # every real build tree has the SDK.
        if [[ -f "$repository/connector-sdk/pyproject.toml" ]]; then
            python3 "$repository/tools/build-connector-python.py" "$2/mash-agent-connector-py"
            chmod 0755 "$2/mash-agent-connector-py"
        else
            echo "stage-connector-readers: no connector-sdk in this tree; Python readers not staged" >&2
        fi
        ;;
    --copy)
        [[ $# == 3 ]] || { echo "usage: stage-connector-readers.sh --copy SOURCE DEST" >&2; exit 2; }
        mkdir -p "$3"
        install -m 0755 "$2/mash-agent-connector-py" "$3/"
        install -m 0644 "$2/connectors.toml" "$3/"
        ;;
    *) echo "usage: stage-connector-readers.sh --profile PROFILE_DIR | --into DIRECTORY | --copy SOURCE DEST" >&2; exit 2 ;;
esac

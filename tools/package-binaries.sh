#!/usr/bin/env bash
# Package this checkout's binaries and their upstream notices for a release.
# Windows callers also pass the DLL names returned by windows-runtime.py.
set -euo pipefail
[[ $# -ge 2 ]] || { echo 'usage: package-binaries.sh BINARY_DIRECTORY ARCHIVE [DLL ...]' >&2; exit 2; }
repository=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
binaries=$(cd "$1" && pwd)
mkdir -p "$(dirname "$2")"
archive=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
shift 2
[[ ! -e $archive ]] || { echo "package-binaries: archive already exists: $archive" >&2; exit 1; }
cp "$repository/crates/mash-server/src/insights/analysis/THIRD_PARTY_NOTICES.txt" "$binaries/THIRD_PARTY_NOTICES.txt"
readers="connectors/agent-readers"
mkdir -p "$binaries/$readers"
install -m 0644 "$repository/packaging/$readers/connectors.toml" "$binaries/$readers/connectors.toml"
case "$archive" in
    *.zip)
        install -m 0755 "$binaries/mash-agent-connector.exe" "$binaries/$readers/"
        for dll in "$@"; do
            install -m 0644 "$binaries/$dll" "$binaries/$readers/"
        done
        (cd "$binaries" && 7z a -tzip "$archive" mash.exe mash-server.exe THIRD_PARTY_NOTICES.txt "$readers" "$@")
        ;;
    *.tar.gz)
        [[ $# == 0 ]] || { echo 'package-binaries: DLLs require a Windows zip archive' >&2; exit 2; }
        install -m 0755 "$binaries/mash-agent-connector" "$binaries/$readers/"
        tar -C "$binaries" -czf "$archive" mash mash-server THIRD_PARTY_NOTICES.txt "$readers"
        ;;
    *) echo 'package-binaries: expected .zip or .tar.gz archive' >&2; exit 2 ;;
esac

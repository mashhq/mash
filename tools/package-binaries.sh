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
case "$archive" in
    *.zip)
        (cd "$binaries" && 7z a -tzip "$archive" mash.exe mash-server.exe THIRD_PARTY_NOTICES.txt "$@")
        ;;
    *.tar.gz)
        [[ $# == 0 ]] || { echo 'package-binaries: DLLs require a Windows zip archive' >&2; exit 2; }
        tar -C "$binaries" -czf "$archive" mash mash-server THIRD_PARTY_NOTICES.txt
        ;;
    *) echo 'package-binaries: expected .zip or .tar.gz archive' >&2; exit 2 ;;
esac

#!/usr/bin/env bash
# Build a signed standalone release for one of the packaged readers.
set -euo pipefail

fail() { printf '%s\n' "$*" >&2; exit 1; }
[[ $# == 5 ]] || fail 'Usage: sign-connector-reader.sh READER_EXECUTABLE ID REVISION MINISIGN_KEY OUTPUT_DIRECTORY'
executable=$1
id=$2
revision=$3
key=$4
output=$5
[[ $id =~ ^[a-z][a-z-]+$ ]] || fail 'Invalid packaged reader ID'
[[ $revision =~ ^[1-9][0-9]{0,9}$ && $revision -le 4294967295 ]] || fail 'Revision must be a positive 32-bit integer'
[[ -f $executable ]] || fail 'Reader executable is missing'
[[ -f $key ]] || fail 'Minisign secret key file is missing'
[[ ! -e $output && ! -L $output ]] || fail 'The output directory already exists'
command -v b3sum >/dev/null || fail 'Install b3sum to package a reader'
command -v minisign >/dev/null || fail 'Install Minisign to package a reader'

repository=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
stage=$(mktemp -d -- "${output}.XXXXXX")
trap 'rm -rf -- "$stage"' EXIT

awk -v wanted="$id" '
    BEGIN { RS = ""; ORS = "\n\n" }
    NR == 1 { protocol = $0; next }
    $0 ~ "\nid = \"" wanted "\"(\n|$)" { print protocol; print; found = 1 }
    END { if (!found) exit 1 }
' "$repository/packaging/connectors/agent-readers/connectors.toml" >"$stage/connectors.toml" ||
    fail 'No packaged reader declares that ID'

reader=mash-agent-connector
[[ $executable != *.exe ]] || reader+=.exe
install -m 0755 "$executable" "$stage/$reader"
{
    printf 'id = "%s"\nrevision = %s\n' "$id" "$revision"
    for member in connectors.toml "$reader"; do
        digest=$(b3sum --no-names -- "$stage/$member")
        bytes=$(wc -c <"$stage/$member")
        printf '\n[files."%s"]\nblake3 = "%s"\nbytes = %s\n' "$member" "$digest" "$bytes"
        if [[ $member == "$reader" ]]; then printf 'executable = true\n'; fi
    done
} >"$stage/package.toml"
minisign -S -s "$key" -m "$stage/package.toml"
python3 - "$stage" "$output" <<'PY'
import os
import sys

os.rename(sys.argv[1], sys.argv[2])
PY

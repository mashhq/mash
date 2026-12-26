#!/usr/bin/env bash
# Offline release archive fixtures; never downloads or installs outside the fixture.
set -euo pipefail
repository=$(cd "$(dirname "$0")/.." && pwd)
scratch=$(mktemp -d "${TMPDIR:?}/install-shell.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT
destination="$scratch/install with 'quotes'"
mkdir -p "$scratch/bin" "$scratch/archive" "$scratch/releases" "$destination"
export TEST_INSTALL_RELEASES="$scratch/releases"
cat > "$scratch/bin/curl" <<'SH'
#!/usr/bin/env bash
set -euo pipefail
while [[ $# -gt 0 ]]; do
    case $1 in
        -o) output=$2; shift 2 ;;
        https:*) url=$1; shift ;;
        *) shift ;;
    esac
done
cp "$TEST_INSTALL_RELEASES/${url##*/}" "$output"
SH
cat > "$scratch/bin/uname" <<'SH'
#!/usr/bin/env bash
if [[ $1 == -s ]]; then echo "${TEST_INSTALL_SYSTEM:-Linux}"; else echo x86_64; fi
SH
# The C library the fixture machine claims to have; empty stands for musl.
cat > "$scratch/bin/getconf" <<'SH'
#!/usr/bin/env bash
[[ $1 == GNU_LIBC_VERSION && -n ${TEST_INSTALL_LIBC-glibc 2.34} ]] || exit 1
echo "${TEST_INSTALL_LIBC-glibc 2.34}"
SH
chmod +x "$scratch/bin/curl" "$scratch/bin/uname" "$scratch/bin/getconf"
export PATH="$scratch/bin:$PATH" MASH_INSTALL_DIR="$destination"
archive=mash-x86_64-unknown-linux-gnu.tar.gz
printf 'cli fixture\n' > "$scratch/archive/mash"
printf 'server fixture\n' > "$scratch/archive/mash-server"
package() {
    tar -C "$scratch/archive" -czf "$scratch/releases/$archive" "$@"
    (cd "$scratch/releases" && sha256sum "$archive" > SHA256SUMS)
}
package mash mash-server
sh "$repository/install.sh" >"$scratch/output"
cmp "$scratch/archive/mash" "$destination/mash"
cmp "$scratch/archive/mash-server" "$destination/mash-server"
[[ -x $destination/mash && -x $destination/mash-server ]]
expected="'$scratch/install with '\\''quotes'\\''/mash'"
grep -Fxq "  $expected qdrant install" "$scratch/output"
grep -Fxq "  $expected init" "$scratch/output"
grep -Fxq "  $expected dash" "$scratch/output"
grep -Fxq 'Then choose either the terminal wizard or the browser dashboard.' "$scratch/output"
grep -Fxq 'To set up in your browser, start the dashboard and open the address it prints.' "$scratch/output"
grep -Fq 'which coding agents can search your chats' "$scratch/output"
readers=connectors/agent-readers
mkdir -p "$scratch/archive/$readers" "$destination/connectors/custom"
printf 'reader fixture\n' > "$scratch/archive/$readers/mash-agent-connector"
printf 'manifest fixture\n' > "$scratch/archive/$readers/connectors.toml"
printf 'user package\n' > "$destination/connectors/custom/connectors.toml"
package mash mash-server "$readers"
sh "$repository/install.sh" >"$scratch/output"
cmp "$scratch/archive/$readers/mash-agent-connector" "$destination/$readers/mash-agent-connector"
cmp "$scratch/archive/$readers/connectors.toml" "$destination/$readers/connectors.toml"
[[ -x $destination/$readers/mash-agent-connector ]]
grep -Fxq 'user package' "$destination/connectors/custom/connectors.toml"
# A C library too old for the binary, or not glibc at all, stops the install
# before anything is downloaded or replaced.
for libc in 'glibc 2.33' 'glibc 1.99' ''; do
    if TEST_INSTALL_LIBC="$libc" sh "$repository/install.sh" >"$scratch/output" 2>&1; then
        echo "Installed on an unsupported C library: '$libc'." >&2; exit 1
    fi
    grep -q 'glibc 2.34 or newer' "$scratch/output"
done
TEST_INSTALL_LIBC='glibc 2.41' sh "$repository/install.sh" >/dev/null
# An Intel Mac is told what Ragabond supports, before anything is downloaded.
if TEST_INSTALL_SYSTEM=Darwin sh "$repository/install.sh" >"$scratch/output" 2>&1; then
    echo 'Installed on an Intel Mac.' >&2; exit 1
fi
grep -Fxq 'mash: Ragabond supports macOS on Apple silicon only, and this is an Intel Mac. Nothing was installed.' "$scratch/output"
# A missing companion must be detected before replacing either installed file.
printf 'replacement\n' > "$scratch/archive/mash"
package mash
if sh "$repository/install.sh" >"$scratch/output" 2>&1; then
    echo 'Incomplete release archive was installed.' >&2; exit 1
fi
grep -Fxq 'cli fixture' "$destination/mash"
grep -Fxq 'server fixture' "$destination/mash-server"

export TEST_INSTALL_SCRIPT="$repository/install.sh" TEST_INSTALL_STEPS="$scratch/steps"
cat > "$scratch/archive/mash" <<'SH'
#!/bin/sh
# The installer asks whether this release has `mash services start`; one from before
# 0.4 answers with a usage error and gets `mash qdrant install` instead.
if [ "$*" = 'services start --help' ]; then
    [ "${TEST_INSTALL_BEFORE_START:-0}" = 1 ] && exit 2
    exit 0
fi
# A release whose `mash init` starts the service lists `--no-services`.
if [ "$*" = 'init --help' ]; then
    [ "${TEST_INSTALL_BEFORE_ONE_COMMAND:-0}" = 1 ] || echo '      --no-services'
    exit 0
fi
printf '%s\n' "$*" >> "$TEST_INSTALL_STEPS"
case "$*" in
    'services start' | 'qdrant install')
        echo 'search service JSON fixture'
        if [ "${TEST_INSTALL_QDRANT_FAIL:-0}" = 1 ]; then
            echo 'search service failure fixture' >&2
            exit 7
        fi ;;
    init)
        [ -t 0 ] && [ -t 1 ] && [ -t 2 ] || exit 8
        printf 'Review the histories\n'
        IFS= read -r answer && [ "$answer" = 'fixture consent' ] || exit 9 ;;
    dash)
        if [ "${TEST_INSTALL_DASH_FAIL:-0}" = 1 ]; then
            echo 'dashboard could not bind' >&2
            exit 11
        fi
        echo 'dashboard listening on http://127.0.0.1:8790' ;;
    *) exit 10 ;;
esac
SH
package mash mash-server
if sh "$repository/install.sh" --setup >"$scratch/output" 2>&1; then
    echo 'Setup ran with redirected output.' >&2; exit 1
fi
grep -q -- '--setup needs an interactive terminal' "$scratch/output"
grep -Fxq 'cli fixture' "$destination/mash"
[[ ! -e $TEST_INSTALL_STEPS ]]

# Setup is one command: `mash init` starts the service itself.
printf 'fixture consent\n' | script -eqc 'cat "$TEST_INSTALL_SCRIPT" | sh -s -- --setup' /dev/null >"$scratch/output"
diff -u <(printf 'init\n') "$TEST_INSTALL_STEPS"
grep -q 'Review the histories' "$scratch/output"
tr -d '\r' <"$scratch/output" | grep -Fq 'It starts the Ragabond service first.'
: > "$TEST_INSTALL_STEPS"
sh "$repository/install.sh" >"$scratch/output"
[[ ! -s $TEST_INSTALL_STEPS ]]
grep -Fxq 'Set Ragabond up with one command. It starts the Ragabond service, then asks which chats to index.' "$scratch/output"
grep -Fxq "  $expected init" "$scratch/output"
grep -Fxq "  $expected dash" "$scratch/output"
if grep -Fq 'services start' "$scratch/output"; then
    echo 'A release that needs one command was told to run two.' >&2; exit 1
fi

# A 0.4 release whose `mash init` does not start the service has it started first.
export TEST_INSTALL_BEFORE_ONE_COMMAND=1
printf 'fixture consent\n' | script -eqc 'cat "$TEST_INSTALL_SCRIPT" | sh -s -- --setup' /dev/null >"$scratch/output"
diff -u <(printf 'services start\ninit\n') "$TEST_INSTALL_STEPS"
grep -q 'Review the histories' "$scratch/output"
tr -d '\r' <"$scratch/output" | grep -Fxq "  $expected dash"
tr -d '\r' <"$scratch/output" | grep -Fxq 'After setup, start the browser dashboard and open the address it prints.'
if grep -q 'search service JSON fixture' "$scratch/output"; then
    echo 'Setup printed the search service JSON.' >&2; exit 1
fi

: > "$TEST_INSTALL_STEPS"
setup_status=0
TEST_INSTALL_QDRANT_FAIL=1 script -eqc 'sh "$TEST_INSTALL_SCRIPT" --setup' /dev/null </dev/null >"$scratch/output" || setup_status=$?
[[ $setup_status == 7 ]]
diff -u <(printf 'services start\n') "$TEST_INSTALL_STEPS"
grep -q 'search service failure fixture' "$scratch/output"
grep -Fq 'Ragabond is installed.' "$scratch/output"
grep -Fq 'https://ragabond.ai/installation/#start-the-ragabond-service' "$scratch/output"
tr -d '\r' <"$scratch/output" | grep -Fxq "  $expected init"
unset TEST_INSTALL_BEFORE_ONE_COMMAND

: > "$TEST_INSTALL_STEPS"
sh "$repository/install.sh" --dashboard >"$scratch/output" 2>&1
diff -u <(printf 'services start\ndash\n') "$TEST_INSTALL_STEPS"
grep -Fxq 'Open the address below in your browser to choose which chats to index.' "$scratch/output"
grep -Fxq 'dashboard listening on http://127.0.0.1:8790' "$scratch/output"
if grep -q 'search service JSON fixture' "$scratch/output"; then
    echo 'Browser setup printed the search service JSON.' >&2; exit 1
fi

: > "$TEST_INSTALL_STEPS"
setup_status=0
TEST_INSTALL_QDRANT_FAIL=1 sh "$repository/install.sh" --dashboard >"$scratch/output" 2>&1 || setup_status=$?
[[ $setup_status == 7 ]]
diff -u <(printf 'services start\n') "$TEST_INSTALL_STEPS"
grep -Fxq "  $expected dash" "$scratch/output"

# A release from before `mash services start` is set up the way it expects.
: > "$TEST_INSTALL_STEPS"
TEST_INSTALL_BEFORE_START=1 sh "$repository/install.sh" --dashboard >"$scratch/output" 2>&1
diff -u <(printf 'qdrant install\ndash\n') "$TEST_INSTALL_STEPS"
grep -Fxq 'Preparing the local search service (Qdrant).' "$scratch/output"
: > "$TEST_INSTALL_STEPS"
TEST_INSTALL_BEFORE_ONE_COMMAND=1 sh "$repository/install.sh" >"$scratch/output"
grep -Fxq "  $expected services start" "$scratch/output"

setup_status=0
TEST_INSTALL_DASH_FAIL=1 sh "$repository/install.sh" --dashboard >"$scratch/output" 2>&1 || setup_status=$?
[[ $setup_status == 11 ]]
grep -Fxq 'dashboard could not bind' "$scratch/output"
echo 'Shell installer fixtures passed.'

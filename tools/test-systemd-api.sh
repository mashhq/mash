#!/usr/bin/env bash
# Disposable process/lifecycle fixtures; never invokes the real systemctl.
set -euo pipefail
repository=$(cd "$(dirname "$0")/.." && pwd)
scratch=$(mktemp -d "${TMPDIR:?}/systemd-api-test.XXXXXXXX")
export TEST_SYSTEMD_ROOT=$scratch
mkdir -p "$scratch/bin" "$scratch/logs" "$scratch/state"
trap 'if [[ -f $scratch/pid ]]; then kill "$(cat "$scratch/pid")" 2>/dev/null || true; fi' EXIT
cat > "$scratch/fixture.rs" <<'RS'
fn main() {
    loop { std::thread::sleep(std::time::Duration::from_secs(1)); }
}
RS
rustc "$scratch/fixture.rs" -o "$scratch/artifact"
cp "$scratch/artifact" "$scratch/mash"
cat > "$scratch/bin/systemctl" <<'SH'
#!/usr/bin/env bash
set -euo pipefail
root=$TEST_SYSTEMD_ROOT
case $2 in
    is-active) [[ $(cat "$root/pid") != 0 ]] ;;
    show)
        if [[ $* == *FragmentPath* ]]; then echo "$root/unit.service";
        else cat "$root/pid"; fi
        ;;
    daemon-reload)
        if [[ ${TEST_FAIL_RELOAD:-0} == 1 ]]; then
            # Fail once so restoration can reload the original unit.
            if [[ ! -e $root/reload-failed ]]; then touch "$root/reload-failed"; exit 1; fi
        fi
        ;;
    stop)
        kill "$(cat "$root/pid")"
        printf '0\n' > "$root/pid"
        if [[ ${TEST_REMOVE_ARTIFACT:-0} == 1 ]]; then rm "$root/artifact"; fi
        ;;
    start)
        # The child must not retain the deployment lock.
        python3 - "$root" <<'PY'
import pathlib, subprocess, sys
root = pathlib.Path(sys.argv[1])
binary = (root / 'unit.service').read_text().strip().split('ExecStart=')[1]
p = subprocess.Popen([binary, '--server-config', 'fixture.toml'], stdin=subprocess.DEVNULL,
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                     close_fds=True, start_new_session=True)
(root / 'pid').write_text(str(p.pid))
PY
        if [[ ${TEST_FAIL_AFTER_START:-0} == 1 ]]; then
            echo accepted > "$root/state/new-write"
            exit 1
        fi
        ;;
    *) exit 2 ;;
esac
SH
cat > "$scratch/bin/curl" <<'SH'
#!/usr/bin/env bash
set -euo pipefail
destination=''
authenticated=false
while [[ $# -gt 0 ]]; do
    case $1 in
        --config) authenticated=true; cat >/dev/null; shift 2 ;;
        --output) destination=$2; shift 2 ;;
        *) shift ;;
    esac
done
if ! $authenticated; then printf 401; exit 0; fi
printf '{"nodes":[]}\n' > "$destination"
SH
chmod +x "$scratch/bin/"*
export PATH="$scratch/bin:$PATH"
echo 'TEST_TOKEN=fixture-token' > "$scratch/environment"
echo '{}' > "$scratch/pointer"
echo '# fixture' > "$scratch/config"
printf '[Service]\nExecStart=%s/mash\n' "$scratch" > "$scratch/unit.service"
systemctl --user start fixture.service
# Stand-ins for persisted service state. PostgreSQL durability has separate
# disposable-backend tests; this fixture checks the process recovery boundary.
echo retained > "$scratch/state/existing-write"
run() {
    bash "$repository/tools/restart-systemd-api.sh" "$1" fixture.service \
        "$scratch/artifact" "$scratch/mash" "$scratch/config" "$scratch/environment" \
        "$scratch/pointer" http://fixture TEST_TOKEN "$scratch/logs" "${@:2}"
}
run preflight
live_pid=$(cat "$scratch/pid")
printf '%s\n' "$$" > "$scratch/pid"
if run check; then echo 'Accepted a different service executable' >&2; exit 1; fi
printf '%s\n' "$live_pid" > "$scratch/pid"
# Fail before activation and restore the previously running executable.
export TEST_REMOVE_ARTIFACT=1
if run install; then exit 1; fi
unset TEST_REMOVE_ARTIFACT
[[ ! -e $scratch/pointer.systemd-pending ]]
[[ $(cat "$scratch/state/existing-write") == retained ]]
cp "$scratch/mash" "$scratch/artifact"
# A start failure can occur after the candidate accepted writes. Never roll back.
export TEST_FAIL_AFTER_START=1
printf 'TEST_TOKEN=next-fixture-token\n' > "$scratch/next-environment"
if run install --next-environment "$scratch/next-environment"; then exit 1; fi
unset TEST_FAIL_AFTER_START
cmp "$scratch/environment" "$scratch/next-environment"
[[ $(cat "$scratch/state/new-write") == accepted ]]
[[ $(cat "$scratch/state/existing-write") == retained ]]
backup=$(cat "$scratch/pointer.systemd-pending")
[[ $(cat "$backup/phase") == activation-started ]]
if run preflight; then echo 'Ignored unfinished rollout' >&2; exit 1; fi
# Simulate operator-verified forward recovery, then exercise ordinary replacement.
rm "$scratch/pointer.systemd-pending"
run install
[[ $(jq -r .deployed "$scratch/pointer") == true ]]
[[ $(cat "$scratch/state/new-write") == accepted ]]
live_pid=$(cat "$scratch/pid")
[[ $(run install | jq -r .unchanged) == true ]]
[[ $(cat "$scratch/pid") == "$live_pid" ]]
# Splitting the shared server from the CLI changes the unit only while stopped.
printf '[Service]\nExecStart=%s/mash-server\n' "$scratch" > "$scratch/next-unit"
split_run() {
    bash "$repository/tools/restart-systemd-api.sh" "$1" fixture.service \
        "$scratch/artifact" "$scratch/mash-server" "$scratch/config" "$scratch/environment" \
        "$scratch/pointer" http://fixture TEST_TOKEN "$scratch/logs" \
        --previous-binary "$scratch/mash" --next-unit "$scratch/next-unit"
}
cp "$scratch/unit.service" "$scratch/unit-before"
sha256sum "$scratch/mash" > "$scratch/cli-before.sha256"
split_run preflight
export TEST_FAIL_RELOAD=1
if split_run install; then echo 'Ignored unit reload failure' >&2; exit 1; fi
unset TEST_FAIL_RELOAD
cmp "$scratch/unit.service" "$scratch/unit-before"
[[ $(readlink "/proc/$(cat "$scratch/pid")/exe") == "$scratch/mash" ]]
[[ ! -e $scratch/pointer.systemd-pending ]]
split_run install
cmp "$scratch/unit.service" "$scratch/next-unit"
sha256sum --check "$scratch/cli-before.sha256" >/dev/null
[[ $(readlink "/proc/$(cat "$scratch/pid")/exe") == "$scratch/mash-server" ]]
live_pid=$(cat "$scratch/pid")
[[ $(split_run install | jq -r .unchanged) == true ]]
[[ $(cat "$scratch/pid") == "$live_pid" ]]
echo 'Systemd deployment fixtures passed.'

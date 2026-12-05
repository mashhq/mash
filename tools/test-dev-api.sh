#!/usr/bin/env bash
set -euo pipefail
umask 077
repository=$(cd "$(dirname "$0")/.." && pwd)
scratch=$(mktemp -d "${TMPDIR:?}/dev-api-test.XXXXXX")
mkdir "$scratch/bin" "$scratch/logs"
old_pid=''
cleanup() {
    if [[ -f "$scratch/pointer.json" ]]; then
        local pid
        pid=$(jq -r .pid "$scratch/pointer.json")
        if [[ "$pid" =~ ^[0-9]+$ && "$pid" -gt 1 ]]; then kill -TERM "$pid" 2>/dev/null || true; fi
    fi
    if [[ -n "$old_pid" ]]; then kill -TERM "$old_pid" 2>/dev/null || true; wait "$old_pid" 2>/dev/null || true; fi
}
trap cleanup EXIT
cat > "$scratch/server.rs" <<'SERVER'
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::fs::write(std::env::var("TEST_API_ARGUMENTS").unwrap(), args.join("\n") + "\n").unwrap();
    if let Ok(path) = std::env::var("TEST_API_FAILED_START_WRITE") {
        std::fs::write(path, "candidate changed durable state").unwrap();
        std::process::exit(1);
    }
    loop { std::thread::sleep(std::time::Duration::from_millis(100)); }
}
SERVER
rustc "$scratch/server.rs" -o "$scratch/server"
cat > "$scratch/bin/curl" <<'CURL'
#!/usr/bin/env bash
set -euo pipefail
destination=''
authenticated=false
while [[ $# -gt 0 ]]; do
    case "$1" in
        --config) authenticated=true; cat >/dev/null; shift 2 ;;
        --output) destination=$2; shift 2 ;;
        *) shift ;;
    esac
done
if [[ "$authenticated" == false ]]; then printf 401; exit 0; fi
if [[ "${TEST_API_ALWAYS_READY:-0}" != 1 ]]; then
    pid=$(jq -r .pid "$TEST_API_POINTER")
    [[ -e "/proc/$pid" && "$(ps -p "$pid" -o stat=)" != Z* ]] || exit 22
fi
printf '%s\n' '{"nodes":[{"node_id":"fixture","revision":7}]}' > "$destination"
CURL
chmod 755 "$scratch/bin/curl"
printf '%s\n' 'TEST_API_TOKEN=test-only-token' > "$scratch/environment"
export TEST_API_POINTER="$scratch/pointer.json"
export TEST_API_ARGUMENTS="$scratch/arguments"
export PATH="$scratch/bin:$PATH"
cd "$scratch"
printf '# test-only server configuration\n' > fixture.toml
"$scratch/server" --server-config fixture.toml &
old_pid=$!
# Right after the fork the process is still the shell; wait for its exec.
for ((attempt=0; attempt<50; attempt++)); do
    if [[ "$(readlink "/proc/$old_pid/exe" 2>/dev/null)" == "$scratch/server" ]]; then break; fi
    sleep 0.1
done
executable=$(readlink "/proc/$old_pid/exe")
[[ "$executable" == "$scratch/server" ]] || { echo 'Fixture server did not start.' >&2; exit 1; }
digest=$(sha256sum "$executable")
jq -n --argjson pid "$old_pid" --arg binary_sha256 "${digest%% *}" \
    '{pid:$pid,binary_sha256:$binary_sha256,source_commit:"fixture"}' > "$TEST_API_POINTER"
bash "$repository/tools/check-dev-api.sh" "$scratch/environment" "$TEST_API_POINTER" \
    http://fixture TEST_API_TOKEN "$scratch/logs" >/dev/null
bash "$repository/tools/check-dev-api.sh" --deployment "$scratch/environment" "$TEST_API_POINTER" \
    http://fixture TEST_API_TOKEN "$scratch/logs" >/dev/null
# A missing artifact fails before stopping the healthy process.
if bash "$repository/tools/restart-dev-api.sh" "$scratch/missing-server" fixture.toml "$scratch/environment" \
    "$TEST_API_POINTER" http://fixture TEST_API_TOKEN "$scratch/logs"; then
    echo 'Missing candidate was accepted.' >&2
    exit 1
fi
new_pid=$(jq -r .pid "$TEST_API_POINTER")
[[ "$new_pid" == "$old_pid" ]]
[[ "$(jq -r .source_commit "$TEST_API_POINTER")" == fixture ]]
[[ ! -e "$TEST_API_POINTER.deploy-pending" ]]
kill -0 "$old_pid"
export TEST_API_ALWAYS_READY=1
previous_pid=$new_pid
bash "$repository/tools/restart-dev-api.sh" "$scratch/server" fixture.toml "$scratch/environment" \
    "$TEST_API_POINTER" http://fixture TEST_API_TOKEN "$scratch/logs" --activate-query --replay-views >/dev/null
grep -qxF -- --activate-query "$TEST_API_ARGUMENTS"
grep -qxF -- --replay-views "$TEST_API_ARGUMENTS"
[[ "$(jq -r .pid "$TEST_API_POINTER")" != "$previous_pid" ]]
[[ "$(jq -r .previous_pid "$TEST_API_POINTER")" == "$previous_pid" ]]
[[ "$(jq -r .source_commit "$TEST_API_POINTER")" == "$(git -C "$repository" rev-parse HEAD)" ]]
[[ "$(ps -p "$(jq -r .pid "$TEST_API_POINTER")" -o sid=)" != "$(ps -p $$ -o sid=)" ]]
bash "$repository/tools/check-dev-api.sh" "$scratch/environment" "$TEST_API_POINTER" \
    http://fixture TEST_API_TOKEN "$scratch/logs" >/dev/null
# A failed start may already have changed durable state. Keep the recovery
# marker and never restart the previous process or discard the candidate write.
previous_pid=$(jq -r .pid "$TEST_API_POINTER")
export TEST_API_FAILED_START_WRITE="$scratch/candidate-write"
export TEST_API_ALWAYS_READY=0
if bash "$repository/tools/restart-dev-api.sh" "$scratch/server" fixture.toml \
    "$scratch/environment" "$TEST_API_POINTER" http://fixture TEST_API_TOKEN "$scratch/logs" \
    --activate-query 2> "$scratch/activation-error"; then
    echo 'Failed candidate activation reported success.' >&2; exit 1
fi
grep -Fq 'Recover forward; no automatic rollback' "$scratch/activation-error"
[[ $(jq -r .pid "$TEST_API_POINTER") == "$previous_pid" ]]
[[ ! -e /proc/$previous_pid || $(ps -p "$previous_pid" -o stat=) == Z* ]]
[[ -f "$TEST_API_POINTER.deploy-pending" ]]
grep -Fxq 'candidate changed durable state' "$scratch/candidate-write"
if bash "$repository/tools/restart-dev-api.sh" "$scratch/server" fixture.toml \
    "$scratch/environment" "$TEST_API_POINTER" http://fixture TEST_API_TOKEN "$scratch/logs" \
    2> "$scratch/pending-error"; then
    echo 'Pending activation was ignored.' >&2; exit 1
fi
grep -Fq 'Unfinished API rollout' "$scratch/pending-error"
# Explicit fixture recovery: no actual database was migrated by the stand-in.
unset TEST_API_FAILED_START_WRITE
"$scratch/server" --server-config fixture.toml &
recovery_pid=$!
jq --argjson pid "$recovery_pid" '.pid=$pid' "$TEST_API_POINTER" > "$scratch/recovered.json"
mv "$scratch/recovered.json" "$TEST_API_POINTER"
rm "$TEST_API_POINTER.deploy-pending"
export TEST_API_ALWAYS_READY=1
# An identical healthy rollout keeps the process; configuration changes restart it.
previous_pid=$(jq -r .pid "$TEST_API_POINTER")
report=$(bash "$repository/tools/restart-dev-api.sh" "$scratch/server" fixture.toml \
    "$scratch/environment" "$TEST_API_POINTER" http://fixture TEST_API_TOKEN "$scratch/logs")
[[ $(jq -r .unchanged <<<"$report") == true ]]
[[ $(jq -r .pid "$TEST_API_POINTER") == "$previous_pid" ]]
printf '# changed configuration\n' >> fixture.toml
bash "$repository/tools/restart-dev-api.sh" "$scratch/server" fixture.toml \
    "$scratch/environment" "$TEST_API_POINTER" http://fixture TEST_API_TOKEN "$scratch/logs" >/dev/null
[[ $(jq -r .pid "$TEST_API_POINTER") != "$previous_pid" ]]
recorded_pid=$(jq -r .pid "$TEST_API_POINTER")
cp -f "$TEST_API_POINTER" "$scratch/valid-pointer.json"
jq '.pid=999999999' "$scratch/valid-pointer.json" > "$TEST_API_POINTER"
if bash "$repository/tools/check-dev-api.sh" "$scratch/environment" "$TEST_API_POINTER" \
    http://fixture TEST_API_TOKEN "$scratch/logs" > /dev/null 2> "$scratch/stale-error"; then
    cp -f "$scratch/valid-pointer.json" "$TEST_API_POINTER"
    echo 'Stale API process record was accepted.' >&2; exit 1
fi
cp -f "$scratch/valid-pointer.json" "$TEST_API_POINTER"
grep -Fq 'reconcile the service manager and release record' "$scratch/stale-error"
kill -0 "$recorded_pid"

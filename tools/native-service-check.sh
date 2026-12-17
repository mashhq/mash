#!/usr/bin/env bash
# End-to-end check of the Mash service without containers, with the real
# pinned PostgreSQL and Qdrant: start, index made-up chats, search, stop,
# start again, and kill one program to see its owner start it again; and
# `mash insights install` with the real `uv`, Python and packages.
#
#   tools/native-service-check.sh MASH_BINARY [HISTORY_DIRECTORY|-] [WORK_DIRECTORY]
#
# MASH_BINARY has `mash-server` beside it (`just native-check` builds both).
# The chats are two made-up Claude Code sessions this script writes. To use
# others, name one Claude Code project folder as HISTORY_DIRECTORY (it is
# copied, never changed) with MASH_CHECK_QUERY and MASH_CHECK_TITLE.
# Everything happens in a throwaway home under WORK_DIRECTORY (default: a
# new temporary directory), with MASH_SERVICE_SUPERVISOR=none, so nothing is
# registered with this user's service manager and the real ~/.mash is not
# touched. It downloads about 140 MB on Linux for the service and about
# 230 MB for the Insights runtime, which it installs, uses and removes.
set -euo pipefail

mash_binary=${1:?usage: native-service-check.sh MASH_BINARY [HISTORY_DIRECTORY|-] [WORK_DIRECTORY]}
history=${2:--}
work=${3:-}
kept=$work
[ -n "$work" ] || work=$(mktemp -d)
query=${MASH_CHECK_QUERY:-fsync stall}
expected=${MASH_CHECK_TITLE:-Why does the fsync stall}

[ -x "$mash_binary" ] || { echo "no executable at $mash_binary" >&2; exit 2; }
[ -x "$(dirname "$mash_binary")/mash-server" ] || { echo "no mash-server beside $mash_binary" >&2; exit 2; }
[ "$history" = - ] || [ -d "$history" ] || { echo "no history directory at $history" >&2; exit 2; }

home=$work/home
service=$home/.mash/service
native=$service/native
mkdir -p "$home/.claude/projects"
if [ "$history" = - ]; then
  # Two made-up sessions, as Claude Code writes them: a line for each message.
  project=$home/.claude/projects/-home-you-demo
  rm -rf "$project"
  mkdir -p "$project"
  session() {
    printf '%s\n' \
      "{\"type\":\"user\",\"sessionId\":\"$1\",\"uuid\":\"$1-1\",\"cwd\":\"/home/you/demo\",\"timestamp\":\"2026-11-0$2T09:00:00Z\",\"message\":{\"role\":\"user\",\"content\":\"$3\"}}" \
      "{\"type\":\"assistant\",\"sessionId\":\"$1\",\"uuid\":\"$1-2\",\"parentUuid\":\"$1-1\",\"cwd\":\"/home/you/demo\",\"timestamp\":\"2026-11-0$2T09:00:30Z\",\"message\":{\"role\":\"assistant\",\"content\":[{\"type\":\"text\",\"text\":\"$4\"}]}}" \
      > "$project/$1.jsonl"
  }
  session 11111111-1111-4111-8111-111111111111 3 \
    "Why does the fsync stall after every build on this machine?" \
    "The build leaves gigabytes of dirty pages, and the next fsync waits for ext4 to write them back. Lowering vm.dirty_bytes shortens the stall."
  session 22222222-2222-4222-8222-222222222222 4 \
    "Rename the retry helper and keep its backoff cap." \
    "Renamed it to retry_with_backoff; the cap stays at thirty seconds."
else
  rm -rf "$home/.claude/projects/$(basename "$history")"
  cp -R "$history" "$home/.claude/projects/"
fi

# A plain environment: nothing of this user's Mash, PostgreSQL or XDG
# settings reaches the service or the client.
mash() {
  env -i HOME="$home" PATH=/usr/bin:/bin:/usr/sbin:/sbin MASH_SERVICE_SUPERVISOR=none \
    "$mash_binary" "$@"
}

now() { date +%s.%N; }
since() { awk -v a="$1" -v b="$(now)" 'BEGIN { printf "%.1f s", b - a }'; }
state() { python3 -c 'import json, sys; s = json.load(open(sys.argv[1])); print(eval(sys.argv[2]))' "$native/state.json" "$1"; }
fail() { echo "FAILED: $*" >&2; exit 1; }
# One of a program's fields in the owner's state, by the program's name.
child() { state "next(c for c in s['children'] if c['child'] == '$1').get('$2', 0)"; }
children() { state "' '.join(c['child'] for c in s['children'])"; }
setting() { sed -n "s/^$1=//p" "$service/.env"; }
# The protocol this checkout speaks: the server refuses requests without it.
protocol=$(bash "$(dirname "${BASH_SOURCE[0]}")/service-protocol.sh")
# A request to the server as this machine; the body is a file or '-'.
server() {
  curl --silent --max-time 120 --output "$work/answer.json" --write-out '%{http_code}' \
    --request POST "http://127.0.0.1:$(setting MASH_PORT)/v1/analytics/runtime" \
    --header "Authorization: Bearer $(setting MASH_NODE_TOKEN)" \
    --header 'x-mash-group: personal' --header 'x-mash-node: desktop' \
    --header "x-mash-protocol: $protocol" \
    --header 'content-type: application/json' --data-binary "@$1"
}

stop_on_exit() { mash services stop > /dev/null 2>&1 || true; }
trap stop_on_exit EXIT

echo "== start (first: downloads and prepares)"
began=$(now)
mash services start --runtime native > "$work/start.json"
echo "first start took $(since "$began")"
grep -q '"runtime":"native"' "$work/start.json" || fail "the start did not report the native runtime"
echo "downloaded programs: $(du -sh "$native/programs" | cut -f1) unpacked"
for program in "$native"/programs/*; do echo "  $(basename "$program"): $(du -sh "$program" | cut -f1)"; done

echo "== refuses another runtime"
if mash services start --runtime docker > /dev/null 2> "$work/refusal.err"; then
  fail "a native service was started with Docker"
fi
grep -q 'was set up with native' "$work/refusal.err" || fail "unexpected refusal: $(cat "$work/refusal.err")"

echo "== init, index, search"
began=$(now)
mash init --yes --no-agents > "$work/init.out" 2> "$work/init.err" || { cat "$work/init.err" >&2; fail "init"; }
echo "init and index took $(since "$began")"
chats() { mash list-chats 2> /dev/null | python3 -c 'import json, sys; print(len(json.load(sys.stdin)["chats"]))'; }
[ "$(chats)" = 2 ] || fail "expected 2 chats, found $(chats)"
mash search "$query" 2> /dev/null | grep -q "$expected" || fail "search did not find \"$expected\""
echo "2 chats listed; search finds \"$expected\""

if [ "$(uname -s)" = Linux ]; then
  echo "== real native deployment rollback and admission"
  deployment=$(cd "$(dirname "${BASH_SOURCE[0]}")/../deployment" && pwd)
  PYTHONPATH="$deployment" PYTHONDONTWRITEBYTECODE=1 python3 -m native.check "$mash_binary" "$work" "$query" "$expected"
fi

echo "== query, which the server answers through the analytics reader role"
if mash query --sql 'SELECT count(*) AS n FROM messages' > "$work/query.out" 2> "$work/query.err"; then
  echo "query answered: $(cut -c1-80 "$work/query.out")"
else
  echo "query failed (exit $?): $(tr '\n' ' ' < "$work/query.err" | cut -c1-400)"
fi

echo "== statement statistics, read with the server's credential; clearing usage resets them"
top_statements() {
  env -i HOME="$home" PATH=/usr/bin:/bin \
    MASH_DATABASE_URL="postgresql://mash:$(setting MASH_POSTGRES_PASSWORD)@127.0.0.1:$(setting MASH_POSTGRES_PORT)/mash" \
    "$(dirname "$mash_binary")/mash-server" --server-config "$native/server.toml" --top-statements 50 \
    > "$work/statements.json" || fail "mash-server --top-statements"
}
reset_at() {
  python3 -c 'import json, sys; r = json.load(open(sys.argv[1])); assert r["kept"] and r["since"], r.get("next"); print(r["since"])' "$work/statements.json"
}
top_statements
python3 -c 'import json, sys; assert json.load(open(sys.argv[1]))["statements"]' "$work/statements.json" \
  || fail "the statement statistics list nothing"
statistics_reset=$(reset_at) || fail "statement statistics are not kept"
mash usage clear --yes > /dev/null 2>&1 || fail "mash usage clear"
top_statements
[ "$(reset_at)" != "$statistics_reset" ] || fail "clearing usage did not reset the statement statistics"
echo "  kept since $statistics_reset; reset by mash usage clear at $(reset_at)"

# Resident memory of the owner and of each program with its helper processes.
memory() {
  owner=$(state 's["pid"]')
  total=$(ps -o rss= -p "$owner" | awk '{ print $1 }') || fail "cannot measure owner memory"
  [[ "$total" =~ ^[0-9]+$ ]] && [ "$total" -gt 0 ] || fail "owner memory is unknown"
  echo "  owner: $(( total / 1024 )) MB"
  for name in $(children); do
    pid=$(child "$name" pid)
    rss=$(ps -o rss= -p "$pid" $(pgrep -P "$pid" | sed 's/^/-p /') 2> /dev/null | awk '{ sum += $1 } END { if (NR) print sum }') || fail "cannot measure $name memory"
    [[ "$rss" =~ ^[0-9]+$ ]] && [ "$rss" -gt 0 ] || fail "$name memory is unknown"
    echo "  $name: $(( rss / 1024 )) MB"
    total=$(( total + rss ))
  done
  echo "  total: $(( total / 1024 )) MB"
}

echo "== idle memory (resident, after 20 s without requests)"
sleep 20
memory

echo "== the Insights runtime: not installed, so the server says how to get it"
printf '%s' '{"operation":"schema"}' > "$work/schema.json"
[ "$(server "$work/schema.json")" = 503 ] || fail "a server without the runtime answered $(cat "$work/answer.json")"
grep -q 'mash insights install' "$work/answer.json" || fail "the refusal does not name the command: $(cat "$work/answer.json")"
mash doctor 2> /dev/null | grep -q 'The Mash Insights runtime is not installed' || fail "doctor does not say the runtime is missing"

# Bytes this computer has received on every interface but loopback; where
# that cannot be read, nothing. Other traffic counts too, so it is an upper
# bound on what a step downloaded.
received() { awk -F'[: ]+' 'NR > 2 && $2 != "lo" { sum += $3 } END { print sum + 0 }' /proc/net/dev 2> /dev/null || echo 0; }

echo "== mash insights install"
began=$(now)
before=$(received)
mash insights install > "$work/insights.json" || fail "insights install"
echo "install took $(since "$began"); this computer received $(( ($(received) - before) / 1000000 )) MB meanwhile"
echo "  packages installed: $(ls -d "$native"/insights/env-*/lib/python*/site-packages/*.dist-info | wc -l)"
python3 -c 'import json, sys
r = json.load(open(sys.argv[1]))
assert r["outcome"] == "installed" and r["restarted"], r
sizes = [r[key] // 1000000 for key in ("environment_bytes", "python_bytes", "uv_bytes")]
print("  on disk: environment %d MB, Python %d MB, uv %d MB" % tuple(sizes))' "$work/insights.json"
[ "$(children)" = "postgres qdrant insights server" ] || fail "the owner runs: $(children)"
for left in .cache .local .config; do
  [ ! -e "$home/$left" ] || fail "the install wrote $home/$left"
done
mash insights install > "$work/insights-again.json" 2> /dev/null
grep -q '"outcome":"current"' "$work/insights-again.json" || fail "a second install was not a no-op: $(cat "$work/insights-again.json")"

echo "== chart data and a validated chart hint, through the server"
mash query --sql 'SELECT role, count(*) AS n FROM messages GROUP BY role' > "$work/rows.json"
python3 -c 'import json, sys
json.dump({"operation": "chart", "result": json.load(open(sys.argv[1])), "chart": {"type": "bar", "x": "role", "y": "n"}}, open(sys.argv[2], "w"))' "$work/rows.json" "$work/chart.json"
[ "$(server "$work/chart.json")" = 200 ] || fail "the chart request: $(cat "$work/answer.json")"
python3 -c 'import json, sys
r = json.load(open(sys.argv[1]))
assert r["ok"] and r["result"]["visualization"]["type"] == "bar", r
print("  the server returned a validated bar chart of", len(r["result"]["rows"]), "rows")' "$work/answer.json"

echo "== the runtime's own port refuses a request without the server's token"
port=$(setting MASH_INSIGHTS_PORT)
reports=$(printf 'a%.0s' $(seq 64))
direct() { curl --silent --output /dev/null --write-out '%{http_code}' --request POST "http://127.0.0.1:$port/run" --header "x-mash-reports: $reports" "$@" --data '{"operation":"schema"}'; }
[ "$(direct)" = 401 ] || fail "the runtime answered a request with no token"
[ "$(direct --header 'Authorization: Bearer wrong')" = 401 ] || fail "the runtime answered a wrong token"
[ "$(direct --header "Authorization: Bearer $(setting MASH_INSIGHTS_TOKEN)")" = 200 ] || fail "the runtime refused its own token"
[ "$(curl --silent --output /dev/null --write-out '%{http_code}' "http://127.0.0.1:$port/healthz")" = 200 ] || fail "the health check needs a token"
echo "  no token: 401; wrong token: 401; the server's token: 200; health check: 200"

echo "== idle memory with the runtime (after 20 s without requests)"
sleep 20
memory

echo "== stop"
began=$(now)
mash services stop > /dev/null
echo "stop took $(since "$began")"
if kill -0 "$owner" 2> /dev/null; then fail "the owner still runs after stop"; fi
for name in $(children); do
  [ "$(child "$name" pid)" = 0 ] || fail "$name is still recorded as running after stop"
done
[ -d "$native/data/postgres" ] || fail "stop removed the history"

echo "== start again (history is still there)"
began=$(now)
mash services start > "$work/restart.json"
echo "second start took $(since "$began")"
grep -q '"outcome":"started"' "$work/restart.json" || fail "the second start was not a plain start: $(cat "$work/restart.json")"
[ "$(chats)" = 2 ] || fail "the chats were lost across a restart"
mash search "$query" 2> /dev/null | grep -q "$expected" || fail "search lost the chat across a restart"
owner=$(state 's["pid"]')
began=$(now)
mash services start > "$work/again.json"
[ "$(state 's["pid"]')" = "$owner" ] || fail "a start while running replaced the owner"
echo "a start while running took $(since "$began") and restarted nothing"

echo "== a killed program is started again by the owner"
owner=$(state 's["pid"]')
for name in $(children); do
  before=$(child "$name" pid)
  kill -9 "$before"
  began=$(now)
  deadline=$(( $(date +%s) + 60 ))
  until [ "$(child "$name" pid)" != "$before" ] && [ "$(child "$name" pid)" != 0 ] && [ "$(child "$name" phase)" = running ]; do
    [ "$(date +%s)" -lt "$deadline" ] || fail "$name was not started again"
    sleep 0.2
  done
  echo "  $name: killed process $before, running again as $(child "$name" pid) after $(since "$began") (restarts: $(child "$name" restarts))"
done
[ "$(state 's["pid"]')" = "$owner" ] || fail "the owner changed"
deadline=$(( $(date +%s) + 90 ))
until mash search "$query" 2> /dev/null | grep -q "$expected"; do
  [ "$(date +%s)" -lt "$deadline" ] || fail "search did not come back after the programs were killed"
  sleep 0.5
done
echo "search answers again"

echo "== an owner that is killed leaves its programs; the next start replaces them"
left=$(child postgres pid)
kill -9 "$owner"
began=$(now)
mash services start > "$work/recovered.json" 2> "$work/recovered.err"
[ "$(state 's["pid"]')" != "$owner" ] || fail "no new owner was started"
if kill -0 "$left" 2> /dev/null; then fail "the PostgreSQL the killed owner left was not stopped"; fi
mash search "$query" 2> /dev/null | grep -q "$expected" || fail "search does not answer after the owner was replaced"
grep 'left by an earlier owner' "$native/logs/owner.log" | sed 's/^/  /'
echo "a start after the owner was killed took $(since "$began")"
owner=$(state 's["pid"]')

echo "== a start that cannot work says which program failed, and the next one tries again"
mash services stop > /dev/null
port=$(sed -n 's/^MASH_PORT=//p' "$service/.env")
python3 -c 'import socket, sys, time
s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(("127.0.0.1", int(sys.argv[1]))); s.listen(); time.sleep(300)' "$port" &
busy=$!
trap 'kill "$busy" 2> /dev/null || true; stop_on_exit' EXIT
sleep 1
began=$(now)
if mash services start > /dev/null 2> "$work/busy.err"; then fail "the service started on a port another program holds"; fi
grep -q 'The Mash server exited' "$work/busy.err" || fail "unexpected failure: $(tail -1 "$work/busy.err")"
echo "the start failed after $(since "$began"): $(tail -1 "$work/busy.err" | cut -c1-220)..."
mash doctor 2> /dev/null | python3 -c 'import json, sys
for finding in json.load(sys.stdin)["findings"]:
    if finding["check"] == "search-service": print("  doctor:", finding["summary"], "|", finding.get("cause", "")[:120], "| repair:", finding.get("repair"))' || true
kill "$busy"; wait "$busy" 2> /dev/null || true
trap stop_on_exit EXIT
mash services start > /dev/null 2>&1 || fail "the service did not start once the port was free"
mash search "$query" 2> /dev/null | grep -q "$expected" || fail "search does not answer after the failed start"
owner=$(state 's["pid"]')
echo "started once the port was free"

echo "== mash insights uninstall: the service goes on without the runtime, saved reports stay"
[ "$(server "$work/chart.json")" = 200 ] || fail "the chart request after the restarts: $(cat "$work/answer.json")"
[ -d "$native/data/insights/reports" ] || fail "the runtime made no reports directory"
mash insights uninstall > "$work/insights-removed.json" || fail "insights uninstall"
grep -q '"outcome":"removed"' "$work/insights-removed.json" || fail "$(cat "$work/insights-removed.json")"
[ "$(children)" = "postgres qdrant server" ] || fail "the owner still runs: $(children)"
[ "$(server "$work/schema.json")" = 503 ] || fail "the server still reaches a runtime"
[ ! -e "$native/programs/python" ] && [ -z "$(ls "$native/insights")" ] || fail "the runtime's files were left"
[ -d "$native/data/insights/reports" ] || fail "uninstalling the runtime removed saved reports"
mash search "$query" 2> /dev/null | grep -q "$expected" || fail "search does not answer after the runtime was removed"
owner=$(state 's["pid"]')

echo "== uninstall stops the service and removes the programs, not the history"
mash uninstall > "$work/uninstall-plan.json"
kill -0 "$owner" 2> /dev/null || fail "the uninstall plan stopped the service"
mash uninstall --yes > "$work/uninstall.json" || fail "uninstall --yes: $(cat "$work/uninstall.json")"
if kill -0 "$owner" 2> /dev/null; then fail "the owner still runs after uninstall"; fi
[ ! -e "$native/programs" ] || fail "uninstall left the downloaded programs"
[ -f "$native/data/postgres/PG_VERSION" ] || fail "uninstall removed the history"
[ -f "$service/.env" ] || fail "uninstall removed the service's credentials"
python3 -c 'import json, sys; print("  kept:", [k["reason"] for k in json.load(open(sys.argv[1]))["kept"] if "history:" in k["reason"]][0])' "$work/uninstall.json"
trap - EXIT
if [ -z "$kept" ]; then
  rm -rf "$work"
  echo "PASSED."
else
  echo "PASSED. Work directory: $work"
fi

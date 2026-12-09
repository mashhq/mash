#!/usr/bin/env bash
# End-to-end check of the Mash service without containers, with the real
# pinned PostgreSQL and Qdrant: start, index made-up chats, search, stop,
# start again, and kill one program to see its owner start it again.
#
#   tools/native-service-check.sh MASH_BINARY HISTORY_DIRECTORY [WORK_DIRECTORY]
#
# MASH_BINARY has `mash-server` beside it. HISTORY_DIRECTORY is one Claude
# Code project folder of made-up chats (it is copied, never changed).
# Everything happens in a throwaway home under WORK_DIRECTORY (default: a
# new temporary directory), with MASH_SERVICE_SUPERVISOR=none, so nothing is
# registered with this user's service manager and the real ~/.mash is not
# touched. It downloads about 140 MB on Linux the first time; a WORK_DIRECTORY
# used before keeps the downloaded programs.
set -euo pipefail

mash_binary=${1:?usage: native-service-check.sh MASH_BINARY HISTORY_DIRECTORY [WORK_DIRECTORY]}
history=${2:?usage: native-service-check.sh MASH_BINARY HISTORY_DIRECTORY [WORK_DIRECTORY]}
work=${3:-$(mktemp -d)}
query=${MASH_CHECK_QUERY:-fsync stall}
expected=${MASH_CHECK_TITLE:-Why does the fsync stall}

[ -x "$mash_binary" ] || { echo "no executable at $mash_binary" >&2; exit 2; }
[ -x "$(dirname "$mash_binary")/mash-server" ] || { echo "no mash-server beside $mash_binary" >&2; exit 2; }
[ -d "$history" ] || { echo "no history directory at $history" >&2; exit 2; }

home=$work/home
service=$home/.mash/service
native=$service/native
mkdir -p "$home/.claude/projects"
rm -rf "$home/.claude/projects/$(basename "$history")"
cp -R "$history" "$home/.claude/projects/"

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

echo "== query, which the server answers through the analytics reader role"
if mash query --sql 'SELECT count(*) AS n FROM messages' > "$work/query.out" 2> "$work/query.err"; then
  echo "query answered: $(cut -c1-80 "$work/query.out")"
else
  echo "query failed (exit $?): $(tr '\n' ' ' < "$work/query.err" | cut -c1-400)"
fi

echo "== idle memory (resident, after 20 s without requests)"
sleep 20
owner=$(state 's["pid"]')
total=0
for entry in "owner:$owner" "postgres:$(state 's["children"][0]["pid"]')" "qdrant:$(state 's["children"][1]["pid"]')" "server:$(state 's["children"][2]["pid"]')"; do
  name=${entry%%:*}; pid=${entry##*:}
  # PostgreSQL's helper processes count with it.
  rss=$(ps -o rss= -p "$pid" $(pgrep -P "$pid" | sed 's/^/-p /' | grep -v "^-p $owner\$" || true) 2> /dev/null | awk '{ sum += $1 } END { print sum + 0 }')
  [ "$name" = owner ] && rss=$(ps -o rss= -p "$pid" | awk '{ print $1 }')
  echo "  $name: $(( rss / 1024 )) MB"
  total=$(( total + rss ))
done
echo "  total: $(( total / 1024 )) MB"

echo "== stop"
began=$(now)
mash services stop > /dev/null
echo "stop took $(since "$began")"
if kill -0 "$owner" 2> /dev/null; then fail "the owner still runs after stop"; fi
for child in 0 1 2; do
  pid=$(state "s['children'][$child]['pid'] if 'pid' in s['children'][$child] else 0")
  [ "$pid" = 0 ] || fail "a program is still recorded as running after stop"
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
for child in 0 1 2; do
  name=$(state "s['children'][$child]['child']")
  before=$(state "s['children'][$child]['pid']")
  kill -9 "$before"
  began=$(now)
  deadline=$(( $(date +%s) + 60 ))
  until [ "$(state "s['children'][$child].get('pid', $before) != $before and s['children'][$child]['phase'] == 'running'")" = True ]; do
    [ "$(date +%s)" -lt "$deadline" ] || fail "$name was not started again"
    sleep 0.2
  done
  echo "  $name: killed process $before, running again as $(state "s['children'][$child]['pid']") after $(since "$began") (restarts: $(state "s['children'][$child]['restarts']"))"
done
[ "$(state 's["pid"]')" = "$owner" ] || fail "the owner changed"
deadline=$(( $(date +%s) + 90 ))
until mash search "$query" 2> /dev/null | grep -q "$expected"; do
  [ "$(date +%s)" -lt "$deadline" ] || fail "search did not come back after the programs were killed"
  sleep 0.5
done
echo "search answers again"

echo "== an owner that is killed leaves its programs; the next start replaces them"
left=$(state 's["children"][0]["pid"]')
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
echo "PASSED. Work directory: $work"

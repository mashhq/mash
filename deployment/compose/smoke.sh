#!/usr/bin/env bash
# Disposable acceptance of the shipped Compose stack against an explicit binary.
set -euo pipefail
if [[ $# != 1 || ! -x $1 ]]; then
    echo 'Usage: bash deployment/compose/smoke.sh /absolute/path/to/mash-server' >&2
    exit 2
fi
source_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# Every route but the readiness probe refuses a request that names no protocol.
protocol=$(bash "$source_dir/../../tools/service-protocol.sh")
artifact_root=${MASH_COMPOSE_ARTIFACTS:-/home/james/scratch/mash-artifacts/compose}
mkdir -p "$artifact_root"
run_dir=$(mktemp -d "$artifact_root/smoke.XXXXXXXX")
project="mash-smoke-$(date +%s)-$$"
cp "$source_dir/compose.yaml" "$source_dir/compose.build.yaml" "$source_dir/Dockerfile" \
    "$source_dir/insights.Dockerfile" \
    "$source_dir/entrypoint.sh" \
    "$source_dir/server.toml" "$source_dir/.dockerignore" \
    "$source_dir/postgres-init.sh" "$run_dir/"
mkdir "$run_dir/bin"
cp "$1" "$run_dir/bin/mash-server"
umask 077
{
    printf 'MASH_POSTGRES_PASSWORD=%s\n' "$(openssl rand -hex 32)"
    printf 'MASH_ANALYTICS_POSTGRES_PASSWORD=%s\n' "$(openssl rand -hex 32)"
    printf 'MASH_QDRANT_KEY=%s\n' "$(openssl rand -hex 32)"
    printf 'MASH_NODE_TOKEN=%s\n' "$(openssl rand -hex 32)"
    printf 'MASH_BIND_ADDRESS=127.0.0.1\nMASH_PORT=0\n'
    printf 'MASH_SERVER_IMAGE=%s\n' "$project"
    printf 'MASH_INSIGHTS_IMAGE=%s-insights\n' "$project"
    printf 'MASH_INSIGHTS_SOURCE=%s\n' "$(cd "$source_dir/../../insights" && pwd)"
    printf 'MASH_NOTICES_SOURCE=%s\n' "$(cd "$source_dir/../../crates/mash-server/src/insights/analysis" && pwd)"
    # The Insights runtime is off unless turned on, as `mash insights install` does.
    printf 'MASH_INSIGHTS=on\nCOMPOSE_PROFILES=insights\nMASH_INSIGHTS_URL=http://insights:8790\n'
} > "$run_dir/.env"
compose=(docker compose --project-name "$project" --project-directory "$run_dir"
    --file "$run_dir/compose.yaml" --file "$run_dir/compose.build.yaml")
cleanup() {
    result=$?
    trap - EXIT
    "${compose[@]}" ps --all > "$run_dir/status.log" 2>&1 || true
    "${compose[@]}" logs --no-color > "$run_dir/services.log" 2>&1 || true
    "${compose[@]}" down --volumes > "$run_dir/cleanup.log" 2>&1 || result=1
    echo "Compose acceptance artifacts: $run_dir"
    exit "$result"
}
trap cleanup EXIT
"${compose[@]}" config --quiet
# The first build installs the Insights runtime's numerical libraries.
"${compose[@]}" up --build --wait --wait-timeout 900 > "$run_dir/startup.log" 2>&1
address=$("${compose[@]}" port mash 8787)
code=$(curl --silent --output /dev/null --write-out '%{http_code}' "http://$address/v1/freshness")
[[ $code == 401 ]] || { echo "Expected unauthenticated HTTP 401, got $code" >&2; exit 1; }
"${compose[@]}" exec -T --env "MASH_PROTOCOL=$protocol" mash sh -ec '
    curl --fail --silent --max-time 10 \
      --header "Authorization: Bearer $MASH_NODE_TOKEN" \
      --header "x-mash-group: personal" --header "x-mash-node: desktop" \
      --header "x-mash-protocol: $MASH_PROTOCOL" \
      http://127.0.0.1:8787/v1/analytics/schema
' > "$run_dir/schema.json"
uv run --no-project python - "$run_dir/schema.json" <<'PY'
import json
import sys
with open(sys.argv[1]) as source:
    schema = json.load(source)
assert schema["format_version"] == 1
assert {"chats", "messages", "turns"} <= {table["name"] for table in schema["tables"]}
PY
check_query() {
    printf '%s\n' '{"sql":"SELECT COUNT(*) AS chats FROM chats","parameters":{}}' |
        "${compose[@]}" exec -T --env "MASH_PROTOCOL=$protocol" mash sh -ec '
            curl --fail --silent --max-time 10 \
              --header "Authorization: Bearer $MASH_NODE_TOKEN" \
              --header "x-mash-group: personal" --header "x-mash-node: desktop" \
              --header "x-mash-protocol: $MASH_PROTOCOL" \
              --header "Content-Type: application/json" --data @- \
              http://127.0.0.1:8787/v1/analytics/query
        ' > "$run_dir/query.json"
    uv run --no-project python - "$run_dir/query.json" <<'PY'
import json
import sys
with open(sys.argv[1]) as source:
    result = json.load(source)
assert result["columns"][0]["name"] == "chats"
assert result["rows"] == [[0]]
assert result["truncated"] is False
PY
}
check_query
# The server's own Insights runtime draws a chart of a query's result and
# keeps saved reports, both for a client that has no Python of its own.
runtime() {
    "${compose[@]}" exec -T --env "MASH_PROTOCOL=$protocol" mash sh -ec '
        curl --fail --silent --max-time 120 \
          --header "Authorization: Bearer $MASH_NODE_TOKEN" \
          --header "x-mash-group: personal" --header "x-mash-node: desktop" \
          --header "x-mash-protocol: $MASH_PROTOCOL" \
          --header "Content-Type: application/json" --header "x-mash-timeout-ms: 60000" \
          --data-binary @- \
          http://127.0.0.1:8787/v1/analytics/runtime
    '
}
check_runtime() {
    uv run --no-project python - "$run_dir/query.json" <<'PY' | runtime > "$run_dir/chart.json"
import json
import sys
with open(sys.argv[1]) as source:
    result = json.load(source)
json.dump({"operation": "chart", "result": result, "chart": {"type": "bar", "x": "chats", "y": "chats"}}, sys.stdout)
PY
    printf '%s' '{"operation":"report_inspect","request":{"action":"list"}}' |
        runtime > "$run_dir/reports.json"
    uv run --no-project python - "$run_dir/chart.json" "$run_dir/reports.json" <<'PY'
import json
import sys
with open(sys.argv[1]) as source:
    chart = json.load(source)
assert chart["ok"] is True, chart
assert chart["result"]["visualization"]["type"] == "bar"
assert chart["result"]["vega_lite"]
with open(sys.argv[2]) as source:
    reports = json.load(source)
assert reports["ok"] is True and reports["result"]["reports"] == [], reports
PY
}
check_runtime
# Restart every container with retained disk volumes, then repeat authenticated health.
"${compose[@]}" down > "$run_dir/stop.log" 2>&1
"${compose[@]}" up --wait --wait-timeout 180 > "$run_dir/restart.log" 2>&1
check_query
check_runtime
echo 'Compose startup, authenticated API, analytical schema, read-only query, Insights runtime and restart passed.'

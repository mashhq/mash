#!/usr/bin/env bash
# Explicit model-free topic capacity HTTP/EXPLAIN tests in owned backends.
# Build mash-server lib tests with --features test-support first.
# Usage: tools/topic-capacity-serving.sh OWN_TEST_BINARY ARTIFACT_DIRECTORY
# Explicitly set MASH_TOPIC_CAPACITY_ANALYZE_DIAGNOSTIC=1: this refreshes only
# the owned fixture's four table statistics and captures the before/after.
# Set MASH_TOPIC_CAPACITY_PREFLIGHT_ONLY=1 for just the small plan diagnostic.
set -euo pipefail
[[ $# == 2 && -x $1 ]] || { echo 'Pass the own test executable and a fresh artifact directory.' >&2; exit 2; }
[[ ${MASH_TOPIC_CAPACITY_ANALYZE_DIAGNOSTIC:-} == 1 ]] \
    || { echo 'Explicitly opt into the captured fixture-only statistics refresh.' >&2; exit 2; }
binary=$(realpath "$1")
checkout=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
target=$(bash "$checkout/tools/target-dir.sh")
[[ $binary == "$target"/debug/deps/mash_server-* || $binary == "$target"/debug/build/mash-server/*/out/mash_server-* ]] \
    || { echo 'Refusing another worktree target.' >&2; exit 2; }
artifact=$(realpath -m "$2")
mkdir -p "$artifact"
[[ ! -e $artifact/trial.log ]] || { echo 'Preserve the previous receipt; use a fresh directory.' >&2; exit 2; }
command -v agent-test >/dev/null
pg=mash-topic-capacity-pg-$BASHPID
qd=mash-topic-capacity-qdrant-$BASHPID
owned=()
memory_peak() {
    local container=$1 pid group value field
    pid=$(docker inspect --format '{{.State.Pid}}' "$container") || return 1
    [[ $pid =~ ^[1-9][0-9]*$ ]] || return 1
    group=$(awk -F: '$1 == "0" {print $3}' "/proc/$pid/cgroup") || return 1
    [[ $group == /* ]] || return 1
    printf 'sampled_at=%s\n' "$(date -u +%FT%TZ)"
    for field in memory.current memory.peak; do
        value=$(cat "/sys/fs/cgroup$group/$field") || return 1
        [[ $value =~ ^[0-9]+$ ]] || return 1
        printf '%s=%s\n' "$field" "$value"
    done
    value=$(cat "/sys/fs/cgroup$group/memory.events") || return 1
    [[ -n $value ]] || return 1
    printf '%s\n' "$value"
}
cleanup() {
    local launcher_status=$? metrics_failed=0
    trap - EXIT
    for container in "${owned[@]}"; do
        # The kernel lifetime peak must be read while this OWN backend lives.
        # Missing measurements are errors, never zero or an inferred success.
        if ! memory_peak "$container" > "$artifact/$container-memory.txt"; then
            printf 'Backend cgroup memory measurement failed: %s\n' "$container" >> "$artifact/measurement-errors.txt"
            metrics_failed=1
        fi
        docker inspect --format '{{json .State}}' "$container" >> "$artifact/container-terminal.jsonl" || true
        docker logs "$container" > "$artifact/$container.log" 2>&1 || true
        docker rm -f "$container" >/dev/null || true
    done
    if [[ $launcher_status == 0 && $metrics_failed != 0 ]]; then launcher_status=70; fi
    printf '%s\n' "$launcher_status" > "$artifact/launcher-exit.txt"
    exit "$launcher_status"
}
trap cleanup EXIT
mkdir -p "$artifact/postgres" "$artifact/qdrant"
# Pinned images must already be present. No pull or model path is permitted.
docker run -d --pull never --name "$pg" --label mash.test=topic-capacity \
    --memory 1g --memory-swap 1g --cpus 2 --shm-size 256m \
    -p 127.0.0.1::5432 -e POSTGRES_DB=mash_test -e POSTGRES_USER=postgres \
    -e POSTGRES_PASSWORD=fixture-only -e MASH_ANALYTICS_POSTGRES_PASSWORD=reader-fixture-only \
    -v "$artifact/postgres:/var/lib/postgresql" \
    -v "$checkout/deployment/compose/postgres-init.sh:/docker-entrypoint-initdb.d/mash-analytics.sh:ro" \
    postgres:19.0-alpine@sha256:5486f5ec5895b1865a92723024e364ed90d09f3def5380251a0523df50608baa \
    postgres -c shared_buffers=128MB > "$artifact/postgres.id"
owned+=("$pg")
docker run -d --pull never --name "$qd" --label mash.test=topic-capacity \
    --memory 1g --memory-swap 1g --cpus 2 -p 127.0.0.1::6333 -p 127.0.0.1::6334 \
    -e QDRANT__TELEMETRY_DISABLED=true -v "$artifact/qdrant:/qdrant/storage" \
    qdrant/qdrant:v1.20.0@sha256:9bfc89f9914fc14876a88c05270685921a55b8877b254a98bcc1cc2f0a424cd2 > "$artifact/qdrant.id"
owned+=("$qd")
for container in "${owned[@]}"; do
    docker inspect --format '{{json .Id}} {{json .Image}} {{json .HostConfig.Memory}} {{json .HostConfig.NanoCpus}} {{json .NetworkSettings.Ports}}' \
        "$container" >> "$artifact/backend-limits.txt"
done
pg_port=$(docker port "$pg" 5432/tcp)
rest_port=$(docker port "$qd" 6333/tcp)
grpc_port=$(docker port "$qd" 6334/tcp)
for attempt in {1..60}; do
    if docker exec "$pg" pg_isready -h 127.0.0.1 -U postgres -d mash_test >/dev/null 2>&1 \
        && curl -fsS "http://$rest_port/readyz" >/dev/null; then break; fi
    [[ $attempt != 60 ]] || { echo 'Owned backends did not become ready.' >&2; exit 1; }
    sleep 1
done
export MASH_TEST_POSTGRES_URL="postgresql://postgres:fixture-only@$pg_port/mash_test"
export MASH_TEST_POSTGRES_ADMIN_URL=$MASH_TEST_POSTGRES_URL
export MASH_TEST_ANALYTICS_POSTGRES_URL="postgresql://mash_analytics_reader:reader-fixture-only@$pg_port/mash_test"
export MASH_TEST_QDRANT_URL="http://$rest_port" MASH_TEST_QDRANT_GRPC_URL="http://$grpc_port"
export MASH_TEST_API_TOKEN=mash-test-fixture-api-token-not-for-production
unset MASH_TEST_MODELS_DIR
export MASH_TOPIC_SQL_ARTIFACT=$artifact MASH_TOPIC_CAPACITY=bounded
export HF_HUB_OFFLINE=1 TRANSFORMERS_OFFLINE=1 HF_DATASETS_OFFLINE=1 CARGO_NET_OFFLINE=true
sha256sum "$binary" > "$artifact/binary.sha256"
git -C "$checkout" rev-parse HEAD > "$artifact/base.txt"
git -C "$checkout" diff > "$artifact/change.patch"
sha256sum "$checkout/crates/mash-history/src/history/analytics/"{scope.sql,topic_selection.rs} \
    "$checkout/crates/mash-history/src/history/analytics/topic_selection/"*.rs \
    "$checkout/crates/mash-server/src/"{stored_topics.rs,stored_topics/timing.rs,stored_topics/tests.rs} \
    "$checkout/crates/mash-server/src/stored_topics/tests/"*.rs \
    "$checkout/crates/mash-server/src/stored_topics/tests/capacity/"*.rs \
    "${BASH_SOURCE[0]}" > "$artifact/source.sha256"
tar -C "$checkout" -cf "$artifact/harness-source.tar" \
    crates/mash-server/src/stored_topics.rs \
    crates/mash-server/src/stored_topics/timing.rs \
    crates/mash-server/src/stored_topics/tests.rs \
    crates/mash-server/src/stored_topics/tests/capacity.rs \
    crates/mash-server/src/stored_topics/tests/capacity \
    crates/mash-history/src/history/analytics/topic_selection.rs \
    crates/mash-history/src/history/analytics/topic_selection \
    crates/mash-history/src/history/analytics/scope.sql tools/topic-capacity-serving.sh
cat /proc/loadavg /proc/pressure/cpu /proc/pressure/io /proc/pressure/memory > "$artifact/host-before.txt"
systemctl --user list-units 'agent-test-*.scope' --no-pager > "$artifact/scopes-before.txt"
date -u +%FT%TZ > "$artifact/start.txt"
set +e
agent-test timeout --signal=TERM --kill-after=5s 600 \
    "$binary" --exact stored_topics::tests::capacity::stored_topics_capacity_shapes_without_models --ignored --nocapture --test-threads=1 > "$artifact/trial.log" 2>&1
result=$?
set -e
date -u +%FT%TZ > "$artifact/end.txt"
cat /proc/loadavg /proc/pressure/cpu /proc/pressure/io /proc/pressure/memory > "$artifact/host-after.txt"
systemctl --user list-units 'agent-test-*.scope' --no-pager > "$artifact/scopes-after.txt"
printf '%s\n' "$result" > "$artifact/exit.txt"
exit "$result"

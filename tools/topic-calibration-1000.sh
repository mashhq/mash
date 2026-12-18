#!/usr/bin/env bash
# One explicit synthetic installed-model trial; never uses existing backends.
# Build first: agent-test cargo test -p mash-server --lib --no-run --offline --jobs 4
# Enable --features test-support and set ORT_LIB_PATH to an existing local archive.
# Usage: tools/topic-calibration-1000.sh BINARY FRESH_ARTIFACT_DIRECTORY
set -euo pipefail
[[ $# == 2 && -x $1 ]] || { echo 'Pass the compiled own test executable and fresh artifact directory.' >&2; exit 2; }
binary=$(realpath "$1")
checkout=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
target=$(bash "$checkout/tools/target-dir.sh")
[[ $binary == "$target"/debug/deps/mash_server-* || $binary == "$target"/debug/build/mash-server/*/out/mash_server-* ]] \
    || { echo 'Refusing another worktree target.' >&2; exit 2; }
test_name=topics::maintenance::calibration::installed_model_full_pipeline_1000
artifact=$2
[[ $artifact == /home/james/scratch/mash-artifacts/overnight-2026-12-17/* ]] \
    || { echo 'Artifacts must stay in the authorized trial directory.' >&2; exit 2; }
mkdir -p "$artifact"
[[ ! -e $artifact/trial.log ]] || { echo 'A trial receipt already exists; do not retry automatically.' >&2; exit 2; }
suffix=$BASHPID
pg=mash-topic-calibration-pg-$suffix
qd=mash-topic-calibration-qdrant-$suffix
owned=()
monitor=
cleanup() {
    if [[ -n $monitor ]]; then kill "$monitor" 2>/dev/null || true; wait "$monitor" 2>/dev/null || true; fi
    for container in "${owned[@]}"; do
        docker inspect --format '{{json .State}}' "$container" >> "$artifact/container-terminal.jsonl" || true
        docker logs "$container" > "$artifact/$container.log" 2>&1 || true
        docker rm -f "$container" >/dev/null || true
    done
}
trap cleanup EXIT
mkdir -p "$artifact/postgres" "$artifact/qdrant"
# Both exact images must already be installed. No pull is permitted.
docker run -d --pull never --name "$pg" --label mash.calibration=topic-1000 \
    --memory 1g --memory-swap 1g --cpus 2 --shm-size 256m \
    -p 127.0.0.1::5432 -e POSTGRES_DB=mash_test -e POSTGRES_USER=postgres \
    -e POSTGRES_PASSWORD=calibration-only -e MASH_ANALYTICS_POSTGRES_PASSWORD=reader-calibration-only \
    -v "$artifact/postgres:/var/lib/postgresql" \
    -v "$checkout/deployment/compose/postgres-init.sh:/docker-entrypoint-initdb.d/mash-analytics.sh:ro" \
    postgres:19.0-alpine@sha256:5486f5ec5895b1865a92723024e364ed90d09f3def5380251a0523df50608baa \
    postgres -c shared_buffers=128MB > "$artifact/postgres.id"
owned+=("$pg")
docker run -d --pull never --name "$qd" --label mash.calibration=topic-1000 \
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
    # Initialization's temporary server accepts Unix sockets only; require TCP.
    if docker exec "$pg" pg_isready -h 127.0.0.1 -U postgres -d mash_test >/dev/null 2>&1 \
        && curl -fsS "http://$rest_port/readyz" >/dev/null; then break; fi
    [[ $attempt != 60 ]] || { echo 'Owned backends did not become ready.' >&2; exit 1; }
    sleep 1
done
export MASH_TEST_POSTGRES_URL="postgresql://postgres:calibration-only@$pg_port/mash_test"
export MASH_TEST_POSTGRES_ADMIN_URL=$MASH_TEST_POSTGRES_URL
export MASH_TEST_ANALYTICS_POSTGRES_URL="postgresql://mash_analytics_reader:reader-calibration-only@$pg_port/mash_test"
export MASH_TEST_QDRANT_URL="http://$rest_port"
export MASH_TEST_QDRANT_GRPC_URL="http://$grpc_port"
export MASH_TEST_API_TOKEN=mash-test-fixture-api-token-not-for-production
export MASH_TEST_MODELS_DIR=/home/james/.mash/models MASH_TOPIC_CALIBRATION=1000
export HF_HUB_OFFLINE=1 TRANSFORMERS_OFFLINE=1 HF_DATASETS_OFFLINE=1
export CARGO_NET_OFFLINE=true DEV_TARGET_DIR=$target CARGO_TARGET_DIR=$target
sha256sum "$binary" > "$artifact/binary.sha256"
sha256sum /home/james/.cache/ort.pyke.io/dfbin/x86_64-unknown-linux-gnu/e454f710f8a49f53aa5b4ff51e3454ae1835777e431c6c35c5255ce6f205fd68/libonnxruntime.a \
    > "$artifact/ort.sha256"
git -C "$checkout" rev-parse HEAD > "$artifact/base.txt"
git -C "$checkout" diff > "$artifact/harness.patch"
# Include new untracked harness modules as well as tracked probes and exact SQL.
(
    cd "$checkout"
    sources=(
        crates/mash-server/src/test_support.rs
        crates/mash-server/src/topics/{maintenance.rs,dialogue_build.rs,embed.rs}
        crates/mash-server/src/topics/maintenance/calibration.rs
        crates/mash-server/src/topics/maintenance/calibration/{corpus.rs,memory.rs}
        crates/mash-history/src/history/analytics/{scope.sql,topic_selection.rs}
        crates/mash-search/src/semantic/models.rs
        tools/topic-calibration-1000.sh justfile
    )
    sha256sum "${sources[@]}" > "$artifact/source.sha256"
    tar -cf "$artifact/harness-source.tar" "${sources[@]}"
)
# Only model manifest entries and exact model file hashes are inspected.
sha256sum /home/james/.mash/models/installed.json > "$artifact/model-marker-before.sha256"
uv run --offline --no-project --python python3 python - "$artifact/models.json" <<'PY'
# This dependency-free external Rust-manifest inventory deliberately uses stdlib
# JSON; no package installation or import from Mash Insights is needed.
import hashlib,json,pathlib,sys
root=pathlib.Path('/home/james/.mash/models')
manifest=root/'installed.json'
assert manifest.stat().st_size<=1048576
x=json.loads(manifest.read_text())
asset=x.get('asset_directory')
assert asset is None or (asset.startswith('.mash-assets-') and len(asset)<=128 and all(c.isascii() and (c.isalnum() or c in '-.') for c in asset))
base=root/asset if asset else root
assert x['embedding_dimensions']==384 and x.get('embedding_available',True)
out={k:x.get(k) for k in ['schema','embedding_model','reranker_model','embedding_dimensions','embedding_available','coreml_embedding']}
out['manifest_sha256']=hashlib.sha256(manifest.read_bytes()).hexdigest()
out['files']=[]
assert 0<len(x['files'])<=4096
for f in x['files']:
    p=pathlib.PurePosixPath(f['path'])
    assert p.parts and not p.is_absolute() and '..' not in p.parts
    q=base/p
    assert q.is_file() and q.stat().st_size==f['size']
    h=hashlib.sha256()
    with q.open('rb') as stream:
        for chunk in iter(lambda:stream.read(1024*1024),b''): h.update(chunk)
    out['files'].append({'path':str(p),'bytes':f['size'],'sha256':h.hexdigest()})
pathlib.Path(sys.argv[1]).write_text(json.dumps(out,indent=2)+'\n')
PY
# Docker memory is outside agent-test's scope; preserve independent counters.
(
    trap - EXIT
    while true; do
        for container in "${owned[@]}"; do
            pid=$(docker inspect --format '{{.State.Pid}}' "$container")
            membership=$(awk -F: '$1=="0" {print $3}' "/proc/$pid/cgroup")
            root=/sys/fs/cgroup$membership
            current=$(cat "$root/memory.current")
            peak=$(cat "$root/memory.peak")
            [[ $current =~ ^[1-9][0-9]*$ && $peak =~ ^[1-9][0-9]*$ ]] || exit 125
            printf '%s %s current=%s peak=%s\n' "$(date -u +%FT%TZ)" "$container" "$current" "$peak"
            printf 'cpu %s ' "$container"
            tr '\n' ',' < "$root/cpu.stat"
            printf '\nio %s ' "$container"
            tr '\n' ',' < "$root/io.stat"
            printf '\n'
        done
        sleep 1
    done
) > "$artifact/backend-memory.log" 2>&1 &
monitor=$!
export MASH_TOPIC_BACKEND_SAMPLER_PID=$monitor
date -u +%FT%TZ > "$artifact/start.txt"
cat /proc/loadavg /proc/pressure/cpu /proc/pressure/io /proc/pressure/memory > "$artifact/host-before.txt"
systemctl --user list-units 'agent-test-*.scope' --no-pager > "$artifact/scopes-before.txt"
# The actual test process and every model thread remain in one admitted scope.
set +e
/home/james/.local/bin/agent-test timeout --signal=TERM --kill-after=5s 600 \
    "$binary" --exact "$test_name" \
    --ignored --nocapture --test-threads=1 > "$artifact/trial.log" 2>&1
result=$?
set -e
date -u +%FT%TZ > "$artifact/end.txt"
cat /proc/loadavg /proc/pressure/cpu /proc/pressure/io /proc/pressure/memory > "$artifact/host-after.txt"
printf '%s\n' "$result" > "$artifact/exit.txt"
sha256sum /home/james/.mash/models/installed.json > "$artifact/model-marker-after.sha256"
cmp "$artifact/model-marker-before.sha256" "$artifact/model-marker-after.sha256" \
    || { echo 'ERROR: model selection marker changed during the trial.' >&2; exit 125; }
kill -0 "$monitor" || { echo 'ERROR: backend memory sampler exited; measurement unknown.' >&2; exit 125; }
exit "$result"

#!/usr/bin/env bash
# Pinned TLC checks. Downloads are explicit; all output stays outside Git.
set -euo pipefail

protocol_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
version=1.7.4
checksum=936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88
if [[ -d /home/james/scratch/mash-artifacts ]]; then
    default_artifacts=/home/james/scratch/mash-artifacts/protocol
else
    default_artifacts=${XDG_CACHE_HOME:-$HOME/.cache}/mash/protocol
fi
artifacts=${MASH_PROTOCOL_ARTIFACTS:-$default_artifacts}
mkdir -p "$artifacts"
artifacts=$(cd -- "$artifacts" && pwd)
repo_dir=$(cd -- "$protocol_dir/.." && pwd)
case "$artifacts/" in
    "$repo_dir/"*) echo 'Protocol artifacts must be outside the checkout' >&2; exit 2 ;;
esac
jar="$artifacts/tools/tla2tools-$version.jar"

verify_jar() {
    [[ -f "$jar" ]] || {
        echo 'TLC is not installed. Run just protocol-tools first.' >&2
        return 1
    }
    printf '%s  %s\n' "$checksum" "$jar" | sha256sum --check --status
}

if [[ ${1:-} == --install-tools ]]; then
    [[ $# == 1 ]] || { echo 'Unexpected install argument' >&2; exit 2; }
    mkdir -p "$artifacts/tools"
    download=$(mktemp "$artifacts/tools/download.XXXXXX")
    trap 'rm -f -- "$download"' EXIT
    curl --fail --location --silent --show-error --retry 3 \
        "https://github.com/tlaplus/tlaplus/releases/download/v$version/tla2tools.jar" \
        --output "$download"
    printf '%s  %s\n' "$checksum" "$download" | sha256sum --check --status
    mv -- "$download" "$jar"
    echo "Installed verified TLC $version: $jar"
    exit 0
fi

for dependency in java timeout sha256sum; do
    command -v "$dependency" >/dev/null || {
        echo "Required command is missing: $dependency" >&2; exit 2;
    }
done
verify_jar || { echo "Missing or incorrect TLC $version jar: $jar" >&2; exit 2; }

models=(AnalyticalReports FleetJobs ServiceControl Publication BackfillOrdering BackfillReceipts BackfillTarget CoverageMerge SharedViews NativeSilver RetryViews LocalUpgrade LocalWriter LocalGold RuntimeUpgrade MutationAdmission SyncTransfer ProgressiveBackfill PublishFairness CommitCertify SystemdCutover LegacyActivation SilverMigration Records SharedRecords RecallBackfill RecordExtraction)
models+=(AnalyticsAuthorization IngestionForgetting SourceCoverage SourceIngestion ArchiveImport)

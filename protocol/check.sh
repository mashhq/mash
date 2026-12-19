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

models=(AnalyticalReports PrivateCopyCleanup ServiceControl NativeShutdown WatcherShutdown NativeRehearsal NativeRollout QueueFlakeRetry CoverageMerge ServiceViews RuntimeUpgrade RuntimeMigration NativeTransactionRetry MutationAdmission CommitCertify ServiceActivation Records RecordLocks RecordExtraction AnalyticsAuthorization IngestionForgetting SourceCoverage SourceIngestion IngestionBatch ArchiveImport SourceViewReadiness RejectedSourceDelivery ProjectLookup SourceDelta ParserCache DialogueTopics)
positive=true
models+=(UsageOutbox)
if [[ ${1:-} == --self-test ]]; then
    [[ $# == 1 ]] || { echo 'Unexpected self-test argument' >&2; exit 2; }
    positive=false
elif [[ $# != 0 ]]; then
    for model in "$@"; do
        case " ${models[*]} " in
            *" $model "*) ;;
            *) echo "Unknown model: $model" >&2; exit 2 ;;
        esac
    done
    models=("$@")
fi

mkdir -p "$artifacts/runs"
run_dir=$(mktemp -d "$artifacts/runs/check.XXXXXX")
echo "TLC logs and counterexamples: $run_dir"

check() {
    local model=$1 config=$2 expected=${3:-} status=0
    local work="$run_dir/$config"
    mkdir -p "$work/tmp"
    cp -- "$protocol_dir/$model.tla" "$protocol_dir/$config.cfg" "$work/"
    (
        cd -- "$work"
        timeout --kill-after=10s 120s java -Xmx1g -XX:+UseParallelGC \
            -Djava.io.tmpdir="$work/tmp" \
            -cp "$jar" tlc2.TLC -workers 1 -seed 1 -fp 0 \
            -metadir "$work/states" \
            -config "$config.cfg" "$model.tla"
    ) >"$work/output.log" 2>&1 || status=$?
    if [[ -z $expected ]]; then
        if [[ $status != 0 ]] || ! grep -Fq 'Model checking completed. No error has been found.' "$work/output.log"; then
            cat "$work/output.log" >&2
            echo "FAIL $config (exit $status)" >&2
            return 1
        fi
        echo "PASS $config"
        grep -E '^[0-9]+ states generated|depth of the complete state graph' "$work/output.log"
    else
        # A parse error, timeout, deadlock or unrelated invariant is NOT success.
        if [[ $status != 12 ]] || ! grep -Eq "Invariant $expected is violated(\\.| by the initial state:)" "$work/output.log"; then
            cat "$work/output.log" >&2
            echo "FAIL $config: expected invariant $expected (exit $status)" >&2
            return 1
        fi
        echo "EXPECTED COUNTEREXAMPLE $config: $expected"
    fi
}

for model in "${models[@]}"; do
    if $positive; then
        check "$model" "$model"
        if [[ $model == MutationAdmission ]]; then
            check MutationAdmission MutationAdmissionTwoSlots
        fi
        if [[ $model == SourceDelta ]]; then
            check SourceDelta SourceDeltaLooseLineage
        fi
        if [[ $model == RuntimeMigration ]]; then
            check RuntimeMigration RuntimeMigrationViewUpdate
        fi
    fi
    case "$model" in
        PrivateCopyCleanup)
            check PrivateCopyCleanup PrivateCopyCleanupNoDrain NoLatePrivateCopy
            check PrivateCopyCleanup PrivateCopyCleanupNoIncomingCheck NoLatePrivateCopy
            ;;
        DialogueTopics)
            check DialogueTopics DialogueTopicsEarlyRelease CertifiedAtPublication
            check DialogueTopics DialogueTopicsNoGenerationGuard NoGenerationOverwrite
            ;;
        ParserCache)
            check ParserCache ParserCacheOldManifest Recoverable
            check ParserCache ParserCacheEarlyManifest Recoverable
            ;;
        ProjectLookup)
            check ProjectLookup ProjectLookupNoLock LookupMatches
            check ProjectLookup ProjectLookupOldSnapshot LookupMatches
            check ProjectLookup ProjectLookupSplitCommit LookupMatches
            ;;
        SourceDelta)
            check SourceDelta SourceDeltaNoBaseCheck Equivalent
            check SourceDelta SourceDeltaBaseAtSend BaseWasApplied
            check SourceDelta SourceDeltaNoLineageCheck Equivalent
            ;;
        RejectedSourceDelivery)
            check RejectedSourceDelivery RejectedSourceDeliverySplit AtomicRejection
            check RejectedSourceDelivery RejectedSourceDeliveryCheckpoint CheckpointOnlyApplied
            check RejectedSourceDelivery RejectedSourceDeliveryReplay ImmutableOutcome
            ;;
        UsageOutbox)
            check UsageOutbox UsageOutboxDuplicate OneCopy
            check UsageOutbox UsageOutboxStale NoResurrection
            check UsageOutbox UsageOutboxLocalOnly LocalOnlyStaysLocal
            ;;
        SourceViewReadiness)
            check SourceViewReadiness SourceViewReadinessNoReadGuard CurrentRequiresEligibleSource
            check SourceViewReadiness SourceViewReadinessNoWriteGuard CertificationReadsEligibleSource
            ;;
        ArchiveImport)
            check ArchiveImport ArchiveImportMissingGuard UploadPreserved
            check ArchiveImport ArchiveImportSplitReceipt AtomicReceipt
            check ArchiveImport ArchiveImportChangedDigest ImmutableOperation
            ;;
        AnalyticsAuthorization)
            check AnalyticsAuthorization AnalyticsAuthorizationNoBackend NoScopeLeak
            check AnalyticsAuthorization AnalyticsAuthorizationNoTransaction NoScopeLeak
            check AnalyticsAuthorization AnalyticsAuthorizationNoDeadline NoScopeLeak
            check AnalyticsAuthorization AnalyticsAuthorizationBroadCleanup InstalledContextPresent
            check AnalyticsAuthorization AnalyticsAuthorizationEarlySnapshot ReadyCanRead
            ;;
        IngestionForgetting)
            check IngestionForgetting IngestionForgettingLateChunks ForgottenStaysErased
            check IngestionForgetting IngestionForgettingRetainedStaging ForgottenStaysErased
            check IngestionForgetting IngestionForgettingLostStamp AcknowledgedStampRetained
            ;;
        SourceCoverage)
            check SourceCoverage SourceCoverageLatestScan CompleteHasNoUnresolved
            check SourceCoverage SourceCoverageRetainedVersions CompleteHasCurrentSources
            check SourceCoverage SourceCoverageLatestDiscovery CompleteHasDiscoveredSources
            ;;
        AnalyticalReports)
            check AnalyticalReports AnalyticalReportsNoGuard RevisionChecked
            ;;
        ServiceControl)
            check ServiceControl ServiceControlMissingReceipt AtMostOnce
            ;;
        NativeShutdown)
            check NativeShutdown NativeShutdownForceKill NeverKillCheckpoint
            ;;
        WatcherShutdown)
            check WatcherShutdown WatcherShutdownWrongSignal AdmittedPassNeverKilled
            check WatcherShutdown WatcherShutdownForceKill AdmittedPassNeverKilled
            check WatcherShutdown WatcherShutdownEarlyStop OldServiceUntilDrain
            check WatcherShutdown WatcherShutdownTransition OldServiceUntilDrain
            ;;
        NativeRehearsal)
            check NativeRehearsal NativeRehearsalDropUnknown DropOnlyAcknowledged
            check NativeRehearsal NativeRehearsalRetryUnknown NoBlindRetry
            ;;
        NativeRollout)
            check NativeRollout NativeRolloutEarlySnapshot AcknowledgedWritesSurvive
            check NativeRollout NativeRolloutEarlyWork AcknowledgedWritesSurvive
            check NativeRollout NativeRolloutLiveRestore RestoreOnlyStopped
            check NativeRollout NativeRolloutForgetCommit CommittedNeverRestored
            ;;
        QueueFlakeRetry)
            check QueueFlakeRetry QueueFlakeRetryNoClaim AtMostOnce
            check QueueFlakeRetry QueueFlakeRetryLostClaim AtMostOnce
            check QueueFlakeRetry QueueFlakeRetryUnknown KnownEvidence
            check QueueFlakeRetry QueueFlakeRetryEarly RecordedBeforeEnqueue
            check QueueFlakeRetry QueueFlakeRetryChangedHead SourceMatches
            ;;
        MutationAdmission)
            check MutationAdmission MutationAdmissionReleaseWorker WorkOwnsCapacity
            check MutationAdmission MutationAdmissionUnfair FairOrder
            ;;
        IngestionBatch)
            check IngestionBatch IngestionBatchSplit AtomicBatch
            check IngestionBatch IngestionBatchEarlySend DurableBeforeSend
            ;;
        SourceIngestion)
            check SourceIngestion SourceIngestionEarlyCheckpoint CheckpointHasReceipt
            check SourceIngestion SourceIngestionSplitReceipt AtomicReceipts
            check SourceIngestion SourceIngestionEarlyVisible CanonicalAtCommit
            check SourceIngestion SourceIngestionEarlyPrune RetainUnacknowledged
            check SourceIngestion SourceIngestionChangedRetry ImmutableCommands
            ;;
        ServiceActivation)
            check ServiceActivation ServiceActivationRollback NoOldBinaryAfterChange
            ;;
        RecordExtraction)
            check RecordExtraction RecordExtractionEarlyCheckpoint CheckpointHasRecords
            check RecordExtraction RecordExtractionStaleSource ReviewedVersionCommitted
            ;;
        RecordLocks)
            check RecordLocks RecordLocksMachineLock SavesWaitOnlyForRecordWriters
            check RecordLocks RecordLocksForgetWithoutRecordLock ForgottenHasNoEvidence
            ;;
        Records)
            check Records RecordsSplitReceipt CompleteReceipt
            check Records RecordsNoRevisionGuard SingleSuccessor
            check Records RecordsReviewNoRevisionGuard EffectiveReviewNamesCurrentRevision
            ;;
        ServiceViews)
            check ServiceViews ServiceViewsReplayClearFirst NeverFalselyCurrent
            check ServiceViews ServiceViewsLostDeletion NeverFalselyCurrent
            ;;
        RuntimeUpgrade)
            check RuntimeUpgrade RuntimeUpgradeNoGuard AdmissionChecked
            ;;
        RuntimeMigration)
            check RuntimeMigration RuntimeMigrationNoGuard NoSupersededCommit
            check RuntimeMigration RuntimeMigrationNoDrain MigrationWaitsForWriters
            check RuntimeMigration RuntimeMigrationViewNoGuard NoSupersededCommit
            check RuntimeMigration RuntimeMigrationViewNoDrain MigrationWaitsForWriters
            ;;
        NativeTransactionRetry)
            check NativeTransactionRetry NativeTransactionRetryOtherErrors RetriesUseConfirmedAcceptAbort
            check NativeTransactionRetry NativeTransactionRetryCommitError RetriesUseConfirmedAcceptAbort
            check NativeTransactionRetry NativeTransactionRetryNoRollback RetriesStartAfterRollback
            check NativeTransactionRetry NativeTransactionRetryChangedIdentity ImmutableRequest
            check NativeTransactionRetry NativeTransactionRetryNoLimit AttemptsBounded
            check NativeTransactionRetry NativeTransactionRetryChangedReceipt ReplayUsesCommittedReceipt
            ;;
        CoverageMerge)
            check CoverageMerge CoverageMergeStaleBug CompletedHasCoverage
            check CoverageMerge CoverageMergeInvalidationBug CompletedHasCoverage
            ;;
        CommitCertify)
            check CommitCertify CommitCertifyBug NoStaleContent
            ;;
    esac
done

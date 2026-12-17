--------------------------- MODULE NativeRollout ---------------------------
EXTENDS Naturals
CONSTANTS EarlySnapshot, EarlyWork, LiveRestore, ForgetCommit
VARIABLES phase, old, candidate, watcher, checked, snapshot, data, accepted,
          schema, committed, restoredLive
vars == <<phase, old, candidate, watcher, checked, snapshot, data, accepted,
          schema, committed, restoredLive>>
Init == /\ phase = "serving" /\ old = TRUE /\ candidate = FALSE
        /\ watcher = TRUE /\ checked = FALSE /\ snapshot = 0
        /\ data = 0 /\ accepted = 0 /\ schema = "old"
        /\ committed = FALSE /\ restoredLive = FALSE
Check == /\ phase = "serving" /\ checked' = TRUE /\ phase' = "checked"
         /\ UNCHANGED <<old, candidate, watcher, snapshot, data, accepted,
                         schema, committed, restoredLive>>
StopWatcher == /\ phase = "checked" /\ watcher' = FALSE
               /\ phase' = "draining"
               /\ UNCHANGED <<old, candidate, checked, snapshot, data, accepted,
                               schema, committed, restoredLive>>
\* The old server can still acknowledge writes until its graceful stop finishes.
OldWrite == /\ old /\ data < 2 /\ data' = data + 1
            /\ accepted' = data'
            /\ UNCHANGED <<phase, old, candidate, watcher, checked, snapshot,
                            schema, committed, restoredLive>>
StopOld == /\ phase = "draining" /\ old' = FALSE /\ phase' = "stopped"
           /\ UNCHANGED <<candidate, watcher, checked, snapshot, data, accepted,
                           schema, committed, restoredLive>>
\* In the implementation this boundary must include ALL service children.
Backup == /\ (phase = "stopped" \/ (EarlySnapshot /\ phase = "draining"))
          /\ snapshot' = data /\ phase' = "backed"
          /\ UNCHANGED <<old, candidate, watcher, checked, data, accepted,
                          schema, committed, restoredLive>>
Start == /\ phase = "backed" /\ candidate' = TRUE /\ old' = FALSE
         /\ schema' = "new" /\ phase' = "validating"
         /\ UNCHANGED <<watcher, checked, snapshot, data, accepted,
                         committed, restoredLive>>
\* One bounded health window; expiry and failure take the same rollback path.
Healthy == /\ phase = "validating" /\ phase' = "healthy"
           /\ UNCHANGED <<old, candidate, watcher, checked, snapshot, data,
                           accepted, schema, committed, restoredLive>>
Fail == /\ phase \in {"validating", "healthy"} /\ phase' = "failed"
        /\ UNCHANGED <<old, candidate, watcher, checked, snapshot, data,
                        accepted, schema, committed, restoredLive>>
\* Atomic durable promotion, not its acknowledgement, permits external work.
Promote == /\ phase = "healthy" /\ committed' = TRUE /\ phase' = "promoting"
           /\ UNCHANGED <<old, candidate, watcher, checked, snapshot, data,
                           accepted, schema, restoredLive>>
Work == /\ candidate /\ (committed \/ EarlyWork) /\ data < 2
        /\ data' = data + 1 /\ accepted' = data'
        /\ UNCHANGED <<phase, old, candidate, watcher, checked, snapshot,
                        schema, committed, restoredLive>>
Ack == /\ phase = "promoting" /\ phase' = "complete" /\ watcher' = TRUE
       /\ UNCHANGED <<old, candidate, checked, snapshot, data, accepted,
                       schema, committed, restoredLive>>
\* A controller crash/lost reply must not turn a committed rollout into failure.
LostReply == /\ phase = "promoting" /\ phase' = "unknown"
             /\ UNCHANGED <<old, candidate, watcher, checked, snapshot, data,
                             accepted, schema, committed, restoredLive>>
StopCandidate == /\ phase \in {"failed", "unknown"}
                 /\ (~committed \/ ForgetCommit)
                 /\ candidate' = FALSE /\ phase' = "rollback"
                 /\ UNCHANGED <<old, watcher, checked, snapshot, data,
                                 accepted, schema, committed, restoredLive>>
Restore == /\ (phase = "rollback" \/ (LiveRestore /\ phase = "failed"))
           /\ data' = snapshot /\ schema' = "old" /\ phase' = "restored"
           /\ restoredLive' = candidate \/ old
           /\ UNCHANGED <<old, candidate, watcher, checked, snapshot,
                           accepted, committed>>
RestartOld == /\ phase = "restored" /\ old' = TRUE /\ watcher' = TRUE
              /\ phase' = "rolledback"
              /\ UNCHANGED <<candidate, checked, snapshot, data, accepted,
                              schema, committed, restoredLive>>
Next == Check \/ StopWatcher \/ OldWrite \/ StopOld \/ Backup \/ Start
        \/ Healthy \/ Fail \/ Promote \/ Work \/ Ack \/ LostReply
        \/ StopCandidate \/ Restore \/ RestartOld
Spec == Init /\ [][Next]_vars
TypeOK == /\ phase \in {"serving", "checked", "draining", "stopped", "backed",
                        "validating", "healthy", "failed", "promoting",
                        "complete", "unknown", "rollback", "restored", "rolledback"}
          /\ old \in BOOLEAN /\ candidate \in BOOLEAN /\ watcher \in BOOLEAN
          /\ checked \in BOOLEAN /\ committed \in BOOLEAN
          /\ restoredLive \in BOOLEAN /\ schema \in {"old", "new"}
          /\ data \in 0..2 /\ accepted \in 0..2 /\ snapshot \in 0..2
AcknowledgedWritesSurvive == data >= accepted
RestoreOnlyStopped == ~restoredLive
OldSchemaCompatible == old => schema = "old"
CandidateChecked == candidate => checked
CommittedNeverRestored == committed => phase \notin {"rollback", "restored", "rolledback"}
=============================================================================

----------------------- MODULE NativeTransactionRetry -----------------------
EXTENDS Naturals, FiniteSets
CONSTANTS MaxAttempts, RetryOther, RetryCommit, SkipRollback,
          ChangeIdentity, IgnoreLimit, ChangeReplay

Original == [operation |-> "installation:1", digest |-> "original"]
Changed == [operation |-> "installation:2", digest |-> "changed"]
Requests == {Original, Changed}
NoReceipt == [operation |-> "", digest |-> "", revision |-> 0]
Receipt(request) ==
    [operation |-> request.operation, digest |-> request.digest, revision |-> 1]
PeerRequests == {Original,
                [operation |-> Original.operation, digest |-> "conflicting"]}
Receipts == {NoReceipt} \cup {Receipt(request): request \in Requests \cup PeerRequests}
Phases == {"ready", "admitted", "working", "commit", "rollback",
           "rolled-back", "unknown", "done", "error"}
Failures == {"none", "accept-deadlock", "accept-other", "validation",
             "admission", "rollback", "commit-unknown", "commit-deadlock"}

VARIABLE state
vars == <<state>>
Init == state = [
    phase |-> "ready", attempt |-> 0, request |-> Original,
    locked |-> FALSE, staged |-> FALSE, candidate |-> NoReceipt,
    failure |-> "none", retryCauses |-> {}, cleanRetries |-> TRUE,
    receipt |-> NoReceipt, canonical |-> "", sequence |-> 0, revision |-> 0,
    commits |-> 0, acknowledged |-> NoReceipt, peerDone |-> FALSE]

CanAttempt == state.attempt < MaxAttempts \/
              (IgnoreLimit /\ state.attempt = MaxAttempts)

\* write() returns only after BEGIN and machine-row admission. Admission
\* errors escape the caller directly and do not consume an accept attempt.
BeginAttempt ==
    /\ state.phase = "ready" /\ CanAttempt
    /\ state' = [state EXCEPT !.phase = "admitted", !.attempt = @ + 1,
                  !.locked = TRUE, !.failure = "none"]
AdmissionFailure ==
    /\ state.phase = "ready"
    /\ state' = [state EXCEPT !.phase = "unknown", !.failure = "admission"]

\* accept() checks the currently committed sequence and digest after locking.
\* The immutable operation key includes the installation and sequence.
Accept ==
    /\ state.phase = "admitted"
    /\ IF state.receipt = NoReceipt
       THEN state' = [state EXCEPT !.phase = "working", !.staged = TRUE,
                        !.candidate = Receipt(state.request)]
       ELSE IF state.receipt.operation = state.request.operation /\
               state.receipt.digest = state.request.digest
            THEN state' = [state EXCEPT !.phase = "commit",
                 !.candidate = IF ChangeReplay
                               THEN [state.receipt EXCEPT !.revision = 2]
                               ELSE state.receipt]
            ELSE state' = [state EXCEPT !.phase = "rollback",
                             !.failure = "validation"]

\* Private writes may precede a failure inside accept(), including inside its
\* CommitSource savepoint. They stay private until the outer COMMIT.
AcceptFailure ==
    /\ state.phase \in {"admitted", "working"}
    /\ \E reason \in {"accept-deadlock", "accept-other"}:
         state' = [state EXCEPT !.phase = "rollback", !.failure = reason]
FinishAccept ==
    /\ state.phase = "working"
    /\ state' = [state EXCEPT !.phase = "commit"]

\* A successful awaited outer rollback clears every private write and lock.
\* Failure of that await is terminal, even if its error carries a retry hint.
Rollback ==
    /\ state.phase = "rollback"
    /\ state' = [state EXCEPT !.phase = "rolled-back", !.locked = FALSE,
                  !.staged = FALSE, !.candidate = NoReceipt]
RollbackFailure ==
    /\ state.phase = "rollback"
    /\ state' = [state EXCEPT !.phase = "unknown", !.failure = "rollback",
                  !.locked = FALSE, !.staged = FALSE, !.candidate = NoReceipt]

\* The bounded randomized timer follows a successful outer rollback. Its
\* passage is abstracted by stuttering while unlocked, with PeerCommit enabled.
Retry ==
    /\ CanAttempt
    /\ ((state.phase = "rolled-back" /\
        (state.failure = "accept-deadlock" \/
         (RetryOther /\ state.failure = "accept-other"))) \/
       (RetryOther /\ state.phase = "unknown" /\
        state.failure \in {"admission", "rollback"}) \/
       (RetryCommit /\ state.phase = "unknown" /\
        state.failure \in {"commit-unknown", "commit-deadlock"}) \/
       (SkipRollback /\ state.phase = "rollback" /\
        state.failure = "accept-deadlock"))
    /\ state' = [state EXCEPT !.phase = "ready",
         !.retryCauses = @ \cup {state.failure},
         !.cleanRetries = @ /\ state.phase = "rolled-back" /\
                          ~state.locked /\ ~state.staged,
         !.request = IF ChangeIdentity THEN Changed ELSE @]

Stop ==
    /\ (state.phase = "unknown" \/
       (state.phase = "rolled-back" /\
        (state.failure # "accept-deadlock" \/ ~CanAttempt)))
    /\ state' = [state EXCEPT !.phase = "error"]

\* Native COMMIT atomically publishes history, receipt, sequence and revision.
\* Receipt replay commits an otherwise unchanged transaction.
Committed ==
    [state EXCEPT
      !.receipt = IF state.staged THEN state.candidate ELSE @,
      !.canonical = IF state.staged THEN state.request.digest ELSE @,
      !.sequence = IF state.staged THEN 1 ELSE @,
      !.revision = IF state.staged THEN 1 ELSE @,
      !.commits = IF state.staged THEN @ + 1 ELSE @,
      !.locked = FALSE, !.staged = FALSE]
Commit ==
    /\ state.phase = "commit"
    /\ state' = [Committed EXCEPT !.phase = "done",
                  !.acknowledged = state.candidate]

\* A lost COMMIT response can hide either durable outcome. A native deadlock
\* reported by COMMIT has no durable effect, but this boundary is still excluded
\* from automatic retry. Eventual connection cleanup is abstracted here.
CommitUnknown ==
    /\ state.phase = "commit"
    /\ \E persisted \in BOOLEAN:
         LET outcome == IF persisted THEN Committed
                        ELSE [state EXCEPT !.locked = FALSE, !.staged = FALSE]
         IN state' = [outcome EXCEPT !.phase = "unknown",
                       !.failure = "commit-unknown", !.candidate = NoReceipt]
CommitDeadlock ==
    /\ state.phase = "commit"
    /\ state' = [state EXCEPT !.phase = "unknown", !.failure = "commit-deadlock",
                  !.locked = FALSE, !.staged = FALSE, !.candidate = NoReceipt]

\* One competing request may commit the same operation or conflicting bytes
\* while this caller owns no machine lock, including between its attempts.
PeerCommit ==
    /\ ~state.locked /\ ~state.peerDone /\ state.receipt = NoReceipt
    /\ \E request \in PeerRequests:
         state' = [state EXCEPT !.receipt = Receipt(request),
           !.canonical = request.digest, !.sequence = 1, !.revision = 1,
           !.commits = @ + 1, !.peerDone = TRUE]

Next == BeginAttempt \/ AdmissionFailure \/ Accept \/ AcceptFailure \/
        FinishAccept \/ Rollback \/ RollbackFailure \/ Retry \/ Stop \/
        Commit \/ CommitUnknown \/ CommitDeadlock \/ PeerCommit
Spec == Init /\ [][Next]_vars /\ WF_vars(Next)

TypeOK ==
    /\ state.phase \in Phases
    /\ state.attempt \in 0..(MaxAttempts + 1)
    /\ state.request \in Requests
    /\ state.locked \in BOOLEAN /\ state.staged \in BOOLEAN
    /\ state.failure \in Failures
    /\ state.retryCauses \subseteq Failures /\ state.cleanRetries \in BOOLEAN
    /\ state.receipt \in Receipts /\ state.acknowledged \in Receipts
    /\ state.candidate \in Receipts
    /\ state.canonical \in {"", "original", "conflicting", "changed"}
    /\ state.sequence \in 0..1 /\ state.revision \in 0..1
    /\ state.commits \in 0..2 /\ state.peerDone \in BOOLEAN
ImmutableRequest == state.request = Original
AttemptsBounded == state.attempt <= MaxAttempts
RetriesUseConfirmedAcceptAbort == state.retryCauses \subseteq {"accept-deadlock"}
RetriesStartAfterRollback == state.cleanRetries
AtomicNativeCommit ==
    /\ state.sequence = state.revision
    /\ state.sequence = state.commits
    /\ (state.receipt = NoReceipt) = (state.sequence = 0)
    /\ state.canonical = state.receipt.digest
AtMostOnce == state.commits <= 1
ReplayUsesCommittedReceipt ==
    state.phase = "commit" /\ ~state.staged => state.candidate = state.receipt
AcknowledgedReceipt ==
    state.acknowledged = NoReceipt \/ state.acknowledged = state.receipt
EventuallyTerminates == <> (state.phase \in {"done", "error"})
=============================================================================

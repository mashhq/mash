------------------------- MODULE IngestionForgetting -------------------------
EXTENDS Naturals
CONSTANTS DiscardLateChunks, RemoveStaging, KeepStamp
VARIABLE state
vars == <<state>>

Init == state = [command |-> 0, forgotten |-> FALSE, metadata |-> FALSE,
                 staged |-> 0, received |-> 0, canonical |-> 0,
                 stamp |-> FALSE, observed |-> FALSE]

\* One per-machine PostgreSQL write transaction admits each action. Commands
\* retain their sequence after forgetting so the client's sealed job can drain.
Begin ==
    /\ state.command = 0
    /\ state' = [state EXCEPT !.command = 1, !.metadata = ~state.forgotten]

Append ==
    /\ state.command \in {1, 2}
    /\ state' = [state EXCEPT
        !.command = @ + 1, !.received = @ + 1,
        !.staged = IF state.forgotten /\ DiscardLateChunks THEN 0 ELSE @ + 1]

Commit ==
    /\ state.command = 3 /\ state.received = 2
    /\ state' = [state EXCEPT !.command = 4,
        !.canonical = IF state.metadata THEN state.staged ELSE 0,
        !.metadata = FALSE, !.staged = 0, !.stamp = TRUE]

\* Forget may meet an active attempt or a committed chat. It commits the
\* tombstone, clears canonical history and erases staged bodies atomically.
Forget ==
    /\ state.command > 0 /\ ~state.forgotten
    /\ state' = [state EXCEPT !.forgotten = TRUE, !.metadata = FALSE,
        !.canonical = 0, !.staged = IF RemoveStaging THEN 0 ELSE @,
        !.stamp = IF KeepStamp THEN @ ELSE FALSE]

\* The next unchanged scan carries the previously acknowledged stamp. The
\* source marker contains no chat metadata, message bodies or ancestry.
Observe ==
    /\ state.command = 4 /\ state.forgotten /\ state.stamp /\ ~state.observed
    /\ state' = [state EXCEPT !.observed = TRUE]

Next == Begin \/ Append \/ Commit \/ Forget \/ Observe
Spec == Init /\ [][Next]_vars
        /\ WF_vars(Begin) /\ WF_vars(Append) /\ WF_vars(Commit) /\ WF_vars(Observe)
TypeOK ==
    /\ state.command \in 0..4 /\ state.forgotten \in BOOLEAN
    /\ state.metadata \in BOOLEAN /\ state.staged \in 0..2
    /\ state.received \in 0..2 /\ state.canonical \in 0..2
    /\ state.stamp \in BOOLEAN /\ state.observed \in BOOLEAN
ForgottenStaysErased ==
    state.forgotten => ~state.metadata /\ state.staged = 0 /\ state.canonical = 0
CanonicalAtCommit == state.command < 4 => state.canonical = 0
QueueCanDrain == <>(state.command = 4)
QueueCanObserve == state.forgotten ~> state.observed
AcknowledgedStampRetained == state.command = 4 => state.stamp
=============================================================================

--------------------------- MODULE SourceIngestion ---------------------------
EXTENDS Naturals, FiniteSets

\* PostgreSQL direct-ingestion contract. One source job with immutable
\* commands Begin, Append, Append, Commit. StartScan/FinishScan and competing
\* sources are outside this bounded model. See README for implementation gaps.
CONSTANTS EarlyCheckpoint, SplitReceipt, EarlyVisible, EarlyPrune, ChangedRetry
VARIABLE state
vars == <<state>>
Commands == 1..4
EmptyReceipts == [i \in Commands |-> 0]

Init == state = [
    journal |-> 0, checkpoint |-> 0, issued |-> 0,
    wire |-> 0, reply |-> 0, head |-> 0,
    receipts |-> EmptyReceipts, staged |-> 0, canonical |-> 0,
    revision |-> 0, stable |-> FALSE]

\* A sealed source job already exists durably: its commands were committed
\* and synced in one transaction before any is sent. The queue is private
\* to one admitted client instance.
Enqueue ==
    /\ state.journal = 0 /\ state.checkpoint < 4
    /\ state' = [state EXCEPT
        !.journal = state.checkpoint + 1, !.issued = state.checkpoint + 1]

Send ==
    /\ state.journal > state.checkpoint
    /\ state.wire = 0 /\ state.reply = 0
    /\ state' = [state EXCEPT !.wire = state.journal]

\* One PostgreSQL transaction advances delivery state, applies the command,
\* and writes its receipt. Only Commit changes canonical history/revision.
Apply ==
    /\ state.wire = state.head + 1 /\ state.wire \in Commands
    /\ LET command == state.wire
           nextStaged == IF command \in {2, 3} THEN state.staged + 1
                         ELSE state.staged
       IN state' = [state EXCEPT
           !.head = command,
           !.receipts[command] = IF SplitReceipt THEN 0 ELSE 1,
           !.staged = nextStaged,
           !.canonical = IF command = 4 \/ EarlyVisible THEN nextStaged
                         ELSE state.canonical,
           !.revision = IF command = 4 THEN 1 ELSE state.revision,
           !.wire = 0,
           !.reply = IF SplitReceipt THEN 0 ELSE command]

\* A matching retry returns its original receipt and makes no history write.
Replay ==
    /\ state.wire \in Commands /\ state.wire <= state.head
    /\ state.receipts[state.wire] = 1
    /\ state' = [state EXCEPT !.reply = state.wire, !.wire = 0]

\* Conflicting bytes for a previously accepted sequence must be rejected.
AcceptChangedRetry ==
    /\ ChangedRetry /\ state.head > 0
    /\ state' = [state EXCEPT !.receipts[state.head] = 2]

\* One SQLite transaction records the receipt, advances the checkpoint and
\* deletes the acknowledged command: none is durable without the others.
Acknowledge ==
    /\ state.reply > state.checkpoint
    /\ state' = [state EXCEPT
        !.checkpoint = state.reply, !.reply = 0, !.journal = 0]

PrematureCheckpoint ==
    /\ EarlyCheckpoint /\ state.journal > state.checkpoint
    /\ state' = [state EXCEPT !.checkpoint = state.journal]

\* The mutation: the command is deleted by a write of its own before its
\* receipt is recorded.
PrematurePrune ==
    /\ EarlyPrune /\ state.journal > state.checkpoint
    /\ state' = [state EXCEPT !.journal = 0]

\* Process/network failure loses in-flight messages and responses. PostgreSQL
\* commits and the client's committed queue survive. Interrupted transactions
\* have no durable effect and are represented by this same action.
Crash ==
    /\ ~state.stable
    /\ state' = [state EXCEPT !.wire = 0, !.reply = 0]

Stabilize ==
    /\ ~state.stable
    /\ state' = [state EXCEPT !.stable = TRUE]

Next == Enqueue \/ Send \/ Apply \/ Replay \/ AcceptChangedRetry
        \/ Acknowledge \/ PrematureCheckpoint \/ PrematurePrune \/ Crash \/ Stabilize
Spec == Init /\ [][Next]_vars
        /\ WF_vars(Enqueue) /\ WF_vars(Send) /\ WF_vars(Apply)
        /\ WF_vars(Replay) /\ WF_vars(Acknowledge)

TypeOK ==
    /\ state.journal \in 0..4 /\ state.checkpoint \in 0..4
    /\ state.issued \in 0..4 /\ state.wire \in 0..4
    /\ state.reply \in 0..4 /\ state.head \in 0..4
    /\ state.receipts \in [Commands -> 0..2]
    /\ state.staged \in 0..2 /\ state.canonical \in 0..2
    /\ state.revision \in 0..1 /\ state.stable \in BOOLEAN
AtomicReceipts == \A i \in 1..state.head: state.receipts[i] # 0
ImmutableCommands == \A i \in Commands: state.receipts[i] # 2
CheckpointHasReceipt ==
    /\ state.checkpoint <= state.head
    /\ \A i \in 1..state.checkpoint: state.receipts[i] = 1
RetainUnacknowledged == state.issued > state.checkpoint => state.journal = state.issued
CanonicalAtCommit ==
    /\ state.canonical = IF state.head = 4 THEN 2 ELSE 0
    /\ state.revision = IF state.head = 4 THEN 1 ELSE 0
EventuallyDelivered == state.stable ~> (state.checkpoint = 4 /\ state.journal = 0)
=============================================================================

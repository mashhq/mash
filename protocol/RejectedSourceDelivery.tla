---------------------------- MODULE RejectedSourceDelivery ----------------------------
EXTENDS Naturals
CONSTANTS SplitRejection, CheckpointRejection, ChangeReplay
VARIABLE state
vars == <<state>>
Commands == 1..2
\* Command one conflicts. Command two contains the repaired source.
Outcome(command) == IF command = 1 THEN "rejected" ELSE "applied"
Init == state = [journal |-> 0, acknowledged |-> 0, checkpoint |-> 0,
    head |-> 0, canonical |-> 1, wire |-> 0, reply |-> 0,
    receipts |-> [command \in Commands |-> "missing"], stable |-> FALSE]
Enqueue == /\ state.journal = 0 /\ state.acknowledged < 2
           /\ state' = [state EXCEPT !.journal = state.acknowledged + 1]
Send == /\ state.journal > state.acknowledged /\ state.wire = 0 /\ state.reply = 0
        /\ state' = [state EXCEPT !.wire = state.journal]
\* Failed reconciliation rolls back before rejection, sequence and receipt commit.
Apply == /\ state.wire = state.head + 1 /\ state.wire \in Commands
         /\ state' = [state EXCEPT !.head = state.wire,
             !.canonical = IF state.wire = 2 THEN 2 ELSE @,
             !.receipts[state.wire] = IF state.wire = 1 /\ SplitRejection
                                     THEN "missing" ELSE Outcome(state.wire),
             !.reply = IF state.wire = 1 /\ SplitRejection THEN 0 ELSE state.wire,
             !.wire = 0]
Replay == /\ state.wire \in Commands /\ state.wire <= state.head
          /\ state.receipts[state.wire] # "missing"
          /\ state' = [state EXCEPT !.reply = state.wire, !.wire = 0,
              !.receipts[state.wire] = IF ChangeReplay THEN "applied" ELSE @]
\* Delivery acknowledgement and the accepted source checkpoint share one state write.
Acknowledge == /\ state.reply > state.acknowledged
               /\ state' = [state EXCEPT !.acknowledged = state.reply,
                   !.checkpoint = IF state.receipts[state.reply] = "applied" \/ CheckpointRejection
                                  THEN state.reply ELSE @, !.reply = 0]
Prune == /\ state.journal > 0 /\ state.journal <= state.acknowledged
         /\ state' = [state EXCEPT !.journal = 0]
Crash == /\ ~state.stable /\ state' = [state EXCEPT !.wire = 0, !.reply = 0]
Stabilize == /\ ~state.stable /\ state' = [state EXCEPT !.stable = TRUE]
Next == Enqueue \/ Send \/ Apply \/ Replay \/ Acknowledge \/ Prune \/ Crash \/ Stabilize
Spec == Init /\ [][Next]_vars /\ WF_vars(Enqueue) /\ WF_vars(Send)
        /\ WF_vars(Apply) /\ WF_vars(Replay) /\ WF_vars(Acknowledge) /\ WF_vars(Prune)
TypeOK == /\ state.journal \in 0..2 /\ state.acknowledged \in 0..2
          /\ state.checkpoint \in 0..2 /\ state.head \in 0..2
          /\ state.canonical \in 1..2 /\ state.wire \in 0..2 /\ state.reply \in 0..2
          /\ state.receipts \in [Commands -> {"missing", "rejected", "applied"}]
          /\ state.stable \in BOOLEAN
AtomicRejection == \A command \in 1..state.head: state.receipts[command] # "missing"
ImmutableOutcome == \A command \in 1..state.head: state.receipts[command] = Outcome(command)
CheckpointOnlyApplied == state.checkpoint # 1
RejectedPreservesHistory == state.canonical = IF state.head = 2 THEN 2 ELSE 1
AcknowledgedHasReceipt == state.acknowledged <= state.head
EventuallyRepaired == state.stable ~> (state.checkpoint = 2 /\ state.journal = 0)
=============================================================================

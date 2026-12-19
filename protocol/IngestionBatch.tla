---------------------------- MODULE IngestionBatch ----------------------------
EXTENDS Naturals

\* Two independently sealed source commits, transmitted singly or together.
\* Statement failure before PostgreSQL COMMIT leaves the old durable state.
\* A client may restart after acknowledging only part of a successful batch.
CONSTANT SplitBatch
VARIABLE state
vars == <<state>>

Init == state = [sealed |-> 0, ack |-> 0, head |-> 0, sent |-> 0,
                 reply |-> 0, history |-> 0, atomic |-> TRUE, stable |-> FALSE]

Seal ==
    /\ state.sealed < 2
    /\ state' = [state EXCEPT !.sealed = @ + 1]

Send ==
    /\ state.ack < state.sealed /\ state.sent = 0 /\ state.reply = 0
    /\ \E last \in (state.ack + 1)..state.sealed:
        state' = [state EXCEPT !.sent = last]

Apply ==
    /\ state.sent > state.head
    /\ LET last == IF SplitBatch /\ state.sent > state.head + 1
                    THEN state.head + 1 ELSE state.sent
       IN state' = [state EXCEPT !.head = last, !.history = last,
                    !.atomic = @ /\ last = state.sent,
                    !.sent = 0, !.reply = last]

Replay ==
    /\ state.sent > 0 /\ state.sent <= state.head
    /\ state' = [state EXCEPT !.reply = state.sent, !.sent = 0]

Acknowledge ==
    /\ state.reply > state.ack
    /\ state' = [state EXCEPT !.ack = @ + 1,
                 !.reply = IF state.ack + 1 = state.reply THEN 0 ELSE @]

Crash ==
    /\ ~state.stable
    /\ state' = [state EXCEPT !.sent = 0, !.reply = 0]

Stabilize ==
    /\ ~state.stable
    /\ state' = [state EXCEPT !.stable = TRUE]

Done == state.ack = 2 /\ UNCHANGED vars
Next == Seal \/ Send \/ Apply \/ Replay \/ Acknowledge \/ Crash \/ Stabilize \/ Done
Spec == Init /\ [][Next]_vars
        /\ WF_vars(Seal) /\ WF_vars(Send) /\ WF_vars(Apply)
        /\ WF_vars(Replay) /\ WF_vars(Acknowledge)
ReceiptAndHistoryAgree == state.ack <= state.head /\ state.head = state.history
AtomicBatch == state.atomic
EventuallyDelivered == state.stable ~> (state.ack = 2)
=============================================================================

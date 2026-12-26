---------------------------- MODULE IngestionBatch ----------------------------
EXTENDS Naturals

\* Two source jobs, sealed and transmitted singly or together.
\* Statement failure before PostgreSQL COMMIT leaves the old durable state.
\* The local receipt transaction advances the whole returned prefix together.
CONSTANT SplitBatch, SendBeforeSeal
VARIABLE state
vars == <<state>>

Init == state = [staged |-> 0, sealed |-> 0, ack |-> 0, head |-> 0, sent |-> 0,
                 reply |-> 0, history |-> 0, atomic |-> TRUE, stable |-> FALSE]

Stage ==
    /\ state.staged < 2
    /\ state' = [state EXCEPT !.staged = @ + 1]

Seal ==
    /\ state.sealed < state.staged
    /\ state' = [state EXCEPT !.sealed = state.staged]

Send ==
    /\ state.sent = 0 /\ state.reply = 0
    /\ LET available == IF SendBeforeSeal THEN state.staged ELSE state.sealed
       IN \E last \in (state.ack + 1)..available:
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
    /\ state' = [state EXCEPT !.ack = state.reply, !.reply = 0]

Crash ==
    /\ ~state.stable
    /\ state' = [state EXCEPT !.sent = 0, !.reply = 0, !.staged = state.sealed]

Stabilize ==
    /\ ~state.stable
    /\ state' = [state EXCEPT !.stable = TRUE]

Done == state.ack = 2 /\ UNCHANGED vars
Next == Stage \/ Seal \/ Send \/ Apply \/ Replay \/ Acknowledge \/ Crash \/ Stabilize \/ Done
Spec == Init /\ [][Next]_vars
        /\ WF_vars(Stage) /\ WF_vars(Seal) /\ WF_vars(Send) /\ WF_vars(Apply)
        /\ WF_vars(Replay) /\ WF_vars(Acknowledge)
ReceiptAndHistoryAgree == state.ack <= state.head /\ state.head = state.history
DurableBeforeSend == state.sent <= state.sealed /\ state.head <= state.sealed
AtomicBatch == state.atomic
EventuallyDelivered == state.stable ~> (state.ack = 2)
=============================================================================

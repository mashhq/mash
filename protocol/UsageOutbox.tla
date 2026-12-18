------------------------------- MODULE UsageOutbox -------------------------------
EXTENDS Naturals
CONSTANTS ResendWritesAgain, AcceptStale, SendWithoutPermission
VARIABLE state
vars == <<state>>

Modes == {"verified-local", "remote-opt-in", "local-only"}

\* One stable event ID. The client can retry indefinitely with the same ID.
\* Authorization here is the result of transport verification or opt-in.
Init == \E mode \in Modes:
    state = [mode |-> mode, captured |-> FALSE, queued |-> FALSE,
        wire |-> FALSE, reply |-> FALSE, stored |-> 0,
        erased |-> FALSE, expired |-> FALSE, offline |-> FALSE]

Capture == /\ ~state.captured /\ ~state.erased /\ ~state.expired
           /\ state' = [state EXCEPT !.captured = TRUE, !.queued = TRUE]
Connect == state' = [state EXCEPT !.offline = ~@]
Send == /\ ~state.offline /\ state.queued /\ ~state.wire /\ ~state.reply
        /\ (state.mode # "local-only" \/ SendWithoutPermission)
        /\ state' = [state EXCEPT !.wire = TRUE]

\* A receipt is returned for an accepted, repeated, erased or expired event.
\* A stale retry cannot reinsert the row after clear, forget or expiry.
Apply == /\ state.wire /\ ~state.offline
         /\ state' = [state EXCEPT !.wire = FALSE, !.reply = TRUE,
             !.stored = IF (~state.erased /\ ~state.expired) \/ AcceptStale
                        THEN IF @ = 0 \/ ResendWritesAgain THEN 1 + @ ELSE @
                        ELSE @]
Acknowledge == /\ state.reply
               /\ state' = [state EXCEPT !.reply = FALSE, !.queued = FALSE]
LoseReply == /\ state.reply
             /\ state' = [state EXCEPT !.reply = FALSE]
Crash == /\ (state.wire \/ state.reply)
         /\ state' = [state EXCEPT !.wire = FALSE, !.reply = FALSE]
Erase == /\ ~state.erased
         /\ state' = [state EXCEPT !.erased = TRUE, !.stored = 0]
Expire == /\ ~state.expired
          /\ state' = [state EXCEPT !.expired = TRUE, !.stored = 0, !.queued = FALSE]

Next == Capture \/ Connect \/ Send \/ Apply \/ Acknowledge \/ LoseReply
        \/ Crash \/ Erase \/ Expire
Spec == Init /\ [][Next]_vars

OneCopy == state.stored \in 0..1
NoResurrection == (state.erased \/ state.expired) => state.stored = 0
LocalOnlyStaysLocal == state.mode = "local-only" => ~state.wire /\ state.stored = 0
==================================================================================

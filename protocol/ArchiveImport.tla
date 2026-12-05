---------------------------- MODULE ArchiveImport ----------------------------
EXTENDS Naturals, FiniteSets
CONSTANTS MissingPristineGuard, SplitReceipt, ChangedDigestReplay
VARIABLE state
vars == <<state>>
Requests == {"first", "retry", "changed", "upload"}
Digest(request) == IF request = "changed" THEN 2 ELSE 1
Init == state = [
    lock |-> "none", phase |-> [r \in Requests |-> "waiting"],
    receipt |-> 0, imported |-> FALSE, imports |-> 0,
    sequence |-> 0, uploaded |-> FALSE,
    reply |-> [r \in Requests |-> 0]]

Acquire(request) ==
    /\ state.lock = "none" /\ state.phase[request] = "waiting"
    /\ state' = [state EXCEPT !.lock = request, !.phase[request] = "locked"]

\* The machine row lock covers receipt lookup, pristine check, streamed rows,
\* validation and the final transaction commit. Streamed rows remain invisible.
Inspect(request) ==
    /\ request # "upload" /\ state.lock = request
    /\ state.phase[request] = "locked"
    /\ IF state.receipt # 0
       THEN state' = [state EXCEPT
           !.reply[request] = IF state.receipt = Digest(request) \/ ChangedDigestReplay
                              THEN state.receipt ELSE 0,
           !.phase[request] = "done", !.lock = "none"]
       ELSE IF (state.sequence = 0 /\ ~state.imported) \/ MissingPristineGuard
            THEN state' = [state EXCEPT !.phase[request] = "staged"]
            ELSE state' = [state EXCEPT !.phase[request] = "done", !.lock = "none"]

Commit(request) ==
    /\ request # "upload" /\ state.lock = request
    /\ state.phase[request] = "staged"
    /\ state' = [state EXCEPT
        !.imported = TRUE, !.imports = @ + 1,
        !.uploaded = FALSE,
        !.receipt = IF SplitReceipt THEN 0 ELSE Digest(request),
        !.reply[request] = IF SplitReceipt THEN 0 ELSE Digest(request),
        !.phase[request] = "done", !.lock = "none"]

Upload ==
    /\ state.lock = "upload" /\ state.phase["upload"] = "locked"
    /\ state' = [state EXCEPT !.sequence = 1, !.uploaded = TRUE,
        !.phase["upload"] = "done", !.lock = "none"]

\* Invalid/truncated input or cancellation before commit rolls back every row.
Abort(request) ==
    /\ state.lock = request
    /\ state' = [state EXCEPT !.phase[request] = "done", !.lock = "none"]

\* A lost response changes no durable state. The independent retry request
\* has the same operation identity and digest as the first request.
LoseResponse(request) ==
    /\ state.reply[request] # 0
    /\ state' = [state EXCEPT !.reply[request] = 0]

Next == (\E request \in Requests:
            Acquire(request) \/ Inspect(request) \/ Commit(request)
            \/ Abort(request) \/ LoseResponse(request)) \/ Upload
Spec == Init /\ [][Next]_vars
TypeOK ==
    /\ state.lock \in Requests \cup {"none"}
    /\ state.phase \in [Requests -> {"waiting", "locked", "staged", "done"}]
    /\ state.receipt \in 0..2 /\ state.imports \in 0..3
    /\ state.sequence \in 0..1 /\ state.imported \in BOOLEAN
    /\ state.uploaded \in BOOLEAN /\ state.reply \in [Requests -> 0..2]
AtomicReceipt == state.imported => state.receipt # 0
ImportOnce == state.imports <= 1
UploadPreserved == state.sequence = 1 => state.uploaded
ImmutableOperation == \A request \in Requests:
    state.reply[request] # 0 => state.reply[request] = Digest(request)
=============================================================================

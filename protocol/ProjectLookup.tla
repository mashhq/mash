---------------------------- MODULE ProjectLookup ----------------------------
EXTENDS Naturals, FiniteSets
CONSTANTS NoLock, OldSnapshot, SplitCommit
VARIABLE state
vars == <<state>>
Writers == {"chat", "alias"}
Values == {"old", "other"}
Resolved(raw, joined) == [v \in Values |-> IF v \notin raw THEN 0
    ELSE IF v = "old" /\ joined THEN 2 ELSE 1]
Init == state = [raw |-> {"other"}, joined |-> FALSE,
    lookup |-> Resolved({"other"}, FALSE), lock |-> "none",
    phase |-> [w \in Writers |-> "waiting"],
    snapshotRaw |-> [w \in Writers |-> {}],
    snapshotJoined |-> [w \in Writers |-> FALSE],
    prepared |-> [w \in Writers |-> Resolved({}, FALSE)]]

Stage(w) ==
    /\ state.phase[w] = "waiting"
    /\ state' = [state EXCEPT !.phase[w] = "staged",
        !.snapshotRaw[w] = state.raw, !.snapshotJoined[w] = state.joined]

Refresh(w) ==
    /\ state.phase[w] = "staged"
    /\ NoLock \/ state.lock = "none"
    /\ LET raw == IF OldSnapshot THEN state.snapshotRaw[w] ELSE state.raw
           joined == IF OldSnapshot THEN state.snapshotJoined[w] ELSE state.joined
       IN state' = [state EXCEPT
           !.lock = IF NoLock THEN "none" ELSE w,
           !.prepared[w] = Resolved(IF w = "chat" THEN raw \cup {"old"} ELSE raw,
                                   IF w = "alias" THEN TRUE ELSE joined),
           !.phase[w] = "ready"]

Commit(w) ==
    /\ state.phase[w] = "ready"
    /\ state' = [state EXCEPT
        !.raw = IF w = "chat" THEN @ \cup {"old"} ELSE @,
        !.joined = IF w = "alias" THEN TRUE ELSE @,
        !.lookup = IF SplitCommit THEN @ ELSE state.prepared[w],
        !.phase[w] = "done", !.lock = "none"]

Abort(w) ==
    /\ state.phase[w] \in {"staged", "ready"}
    /\ state' = [state EXCEPT !.phase[w] = "done",
        !.lock = IF @ = w THEN "none" ELSE @]

Next == \E w \in Writers: Stage(w) \/ Refresh(w) \/ Commit(w) \/ Abort(w)
LookupMatches == state.lookup = Resolved(state.raw, state.joined)
Spec == Init /\ [][Next]_vars
=============================================================================

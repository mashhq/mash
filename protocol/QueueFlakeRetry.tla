-------------------------- MODULE QueueFlakeRetry --------------------------
EXTENDS Naturals, FiniteSets
CONSTANTS ClaimOnce, KeepClaim, RequireKnown, RequireRecord, MatchHead
Waiters == {1, 2}
Heads == {1, 2}
VARIABLES head, phase, seen, known, claims, beads, enqueues, events
vars == <<head, phase, seen, known, claims, beads, enqueues, events>>
Init == /\ head = 1 /\ phase = [w \in Waiters |-> "new"]
        /\ seen = [w \in Waiters |-> 0] /\ known = [w \in Waiters |-> FALSE]
        /\ claims = {} /\ beads = {} /\ enqueues = [h \in Heads |-> 0]
        /\ events = {}
Observe(w) == /\ phase[w] = "new"
              /\ phase' = [phase EXCEPT ![w] = "observed"]
              /\ seen' = [seen EXCEPT ![w] = head]
              /\ known' \in {[known EXCEPT ![w] = TRUE], [known EXCEPT ![w] = FALSE]}
              /\ UNCHANGED <<head, claims, beads, enqueues, events>>
Claim(w) == /\ phase[w] = "observed" /\ seen[w] = head
            /\ (~RequireKnown \/ known[w])
            /\ (~ClaimOnce \/ seen[w] \notin claims)
            /\ claims' = claims \cup {seen[w]}
            /\ phase' = [phase EXCEPT ![w] = "claimed"]
            /\ UNCHANGED <<head, seen, known, beads, enqueues, events>>
StartRecord(w) == /\ phase[w] = "claimed"
                  /\ phase' = [phase EXCEPT ![w] = "recording"]
                  /\ UNCHANGED <<head, seen, known, claims, beads, enqueues, events>>
BeadsCommit(w) == /\ phase[w] = "recording"
                  /\ beads' = beads \cup {seen[w]}
                  /\ phase' = [phase EXCEPT ![w] = "written"]
                  /\ UNCHANGED <<head, seen, known, claims, enqueues, events>>
Acknowledge(w) == /\ phase[w] = "written"
                  /\ phase' = [phase EXCEPT ![w] = "recorded"]
                  /\ UNCHANGED <<head, seen, known, claims, beads, enqueues, events>>
Enqueue(w) == /\ phase[w] \in (IF RequireRecord THEN {"recorded"} ELSE {"claimed", "recorded"})
              /\ (~MatchHead \/ seen[w] = head) /\ enqueues[seen[w]] < 2
              /\ enqueues' = [enqueues EXCEPT ![seen[w]] = @ + 1]
              /\ events' = events \cup {[source |-> seen[w], current |-> head,
                                         known |-> known[w], recorded |-> seen[w] \in beads]}
              /\ phase' = [phase EXCEPT ![w] = "enqueued"]
              /\ UNCHANGED <<head, seen, known, claims, beads>>
\* Covers failure before Beads commits, a lost Beads reply after commit, and
\* a lost enqueue reply. Only claim retention matters on a later invocation.
Crash(w) == /\ phase[w] \in {"claimed", "recording", "written", "recorded", "enqueued"}
            /\ phase' = [phase EXCEPT ![w] = "stopped"]
            /\ claims' = IF KeepClaim THEN claims ELSE claims \ {seen[w]}
            /\ UNCHANGED <<head, seen, known, beads, enqueues, events>>
Restart(w) == /\ phase[w] = "stopped"
              /\ phase' = [phase EXCEPT ![w] = "new"]
              /\ seen' = [seen EXCEPT ![w] = 0]
              /\ known' = [known EXCEPT ![w] = FALSE]
              /\ UNCHANGED <<head, claims, beads, enqueues, events>>
ChangeHead == /\ head = 1 /\ head' = 2
              /\ UNCHANGED <<phase, seen, known, claims, beads, enqueues, events>>
Next == ChangeHead \/ \E w \in Waiters : Observe(w) \/ Claim(w) \/ StartRecord(w)
        \/ BeadsCommit(w) \/ Acknowledge(w) \/ Enqueue(w) \/ Crash(w) \/ Restart(w)
Spec == Init /\ [][Next]_vars
TypeOK == /\ head \in Heads /\ seen \in [Waiters -> Heads \cup {0}]
          /\ phase \in [Waiters -> {"new", "observed", "claimed", "recording", "written", "recorded", "enqueued", "stopped"}]
          /\ known \in [Waiters -> BOOLEAN] /\ claims \subseteq Heads /\ beads \subseteq Heads
          /\ enqueues \in [Heads -> 0..2]
AtMostOnce == \A h \in Heads : enqueues[h] <= 1
KnownEvidence == \A event \in events : event.known
RecordedBeforeEnqueue == \A event \in events : event.recorded
SourceMatches == \A event \in events : event.source = event.current
=============================================================================

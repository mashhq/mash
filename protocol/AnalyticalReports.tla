-------------------------- MODULE AnalyticalReports --------------------------
EXTENDS Naturals, TLC
CONSTANT RevisionGuard
Requests == {"editA", "editB", "refresh", "delete"}
VARIABLES revision, exists, owner, phase, staleAccepted
vars == <<revision, exists, owner, phase, staleAccepted>>

Init == /\ revision = 1
        /\ exists = TRUE
        /\ owner = "none"
        /\ phase = [r \in Requests |-> "new"]
        /\ staleAccepted = FALSE

\* Every request was made against revision 1. Each FileLock acquisition
\* checks that revision again before preparing a replacement or returning.
Acquire(r) == /\ phase[r] = "new"
              /\ owner = "none"
              /\ owner' = r
              /\ phase' = [phase EXCEPT ![r] = "locked"]
              /\ UNCHANGED <<revision, exists, staleAccepted>>

Check(r) == /\ owner = r /\ phase[r] = "locked"
            /\ phase' = [phase EXCEPT ![r] =
                 IF exists /\ (~RevisionGuard \/ revision = 1)
                 THEN "prepared" ELSE "done"]
            /\ owner' = IF exists /\ (~RevisionGuard \/ revision = 1)
                        THEN r ELSE "none"
            /\ UNCHANGED <<revision, exists, staleAccepted>>

\* Atomic replace after a complete temporary-file write, or unlink for
\* delete. A refresh only returns in memory and never persists result rows.
Commit(r) == /\ owner = r /\ phase[r] = "prepared"
             /\ staleAccepted' = (staleAccepted \/ revision # 1 \/ ~exists)
             /\ revision' = IF r \in {"editA", "editB"}
                            THEN revision + 1 ELSE revision
             /\ exists' = IF r = "delete" THEN FALSE ELSE exists
             /\ phase' = [phase EXCEPT ![r] = "done"]
             /\ owner' = "none"

\* Interruption before replace leaves the prior file intact. Interruption
\* after replace has the same durable state as Commit, without an ACK.
Crash(r) == /\ owner = r
            /\ owner' = "none"
            /\ phase' = [phase EXCEPT ![r] = "done"]
            /\ UNCHANGED <<revision, exists, staleAccepted>>

Next == \E r \in Requests: Acquire(r) \/ Check(r) \/ Commit(r) \/ Crash(r)
Spec == Init /\ [][Next]_vars
TypeOK == /\ revision \in 1..3
          /\ exists \in BOOLEAN
          /\ owner \in Requests \cup {"none"}
          /\ phase \in [Requests -> {"new", "locked", "prepared", "done"}]
          /\ staleAccepted \in BOOLEAN
RevisionChecked == ~staleAccepted
=============================================================================

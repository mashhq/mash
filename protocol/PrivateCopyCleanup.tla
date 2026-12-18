------------------------- MODULE PrivateCopyCleanup -------------------------
EXTENDS Naturals, FiniteSets
CONSTANTS Drain, FilterIncoming
Writers == {"first", "second", "later"}
VARIABLES phase, forgotten, cleanup, privateCopy
vars == <<phase, forgotten, cleanup, privateCopy>>
Active == {w \in Writers : phase[w] \in {"admitted", "dirty", "clean"}}

Init == /\ phase = [w \in Writers |-> "new"]
        /\ forgotten = FALSE
        /\ cleanup = "none"
        /\ privateCopy = FALSE

\* One permit per native request, two in the actual Insights admission pool.
\* A queued fair cleanup prevents later requests overtaking it.
Begin(w) == /\ phase[w] = "new"
            /\ cleanup \in {"none", "done", "failed"}
            /\ Cardinality(Active) < 2
            /\ phase' = [phase EXCEPT ![w] = "admitted"]
            /\ UNCHANGED <<forgotten, cleanup, privateCopy>>

\* Only a pre-forget canonical snapshot can contain the forgotten material.
Capture(w) == /\ phase[w] = "admitted"
              /\ phase' = [phase EXCEPT ![w] = IF forgotten THEN "clean" ELSE "dirty"]
              /\ UNCHANGED <<forgotten, cleanup, privateCopy>>

\* An old scoring response can arrive as a new request after cleanup. Its
\* committed-tombstone check runs before saving, under the same admission.
Incoming(w) == /\ phase[w] = "admitted"
               /\ phase' = [phase EXCEPT ![w] = IF forgotten /\ FilterIncoming THEN "clean" ELSE "dirty"]
               /\ UNCHANGED <<forgotten, cleanup, privateCopy>>

\* The store's file lock excludes a save during its scan, not after its return.
Finish(w) == /\ phase[w] \in {"dirty", "clean"}
             /\ cleanup # "scanning"
             /\ privateCopy' = (privateCopy \/ phase[w] = "dirty")
             /\ phase' = [phase EXCEPT ![w] = "done"]
             /\ UNCHANGED <<forgotten, cleanup>>
Exit(w) == /\ w \in Active
           /\ phase' = [phase EXCEPT ![w] = "done"]
           /\ UNCHANGED <<forgotten, cleanup, privateCopy>>

\* Canonical commit precedes best-effort cleanup; failure never reverses it.
Forget == /\ ~forgotten
          /\ forgotten' = TRUE
          /\ cleanup' = "waiting"
          /\ UNCHANGED <<phase, privateCopy>>
Acquire == /\ cleanup = "waiting"
           /\ Cardinality(Active) <= (IF Drain THEN 0 ELSE 1)
           /\ cleanup' = "scanning"
           /\ UNCHANGED <<phase, forgotten, privateCopy>>
Scan == /\ cleanup = "scanning"
        /\ privateCopy' = FALSE
        /\ cleanup' = "done"
        /\ UNCHANGED <<phase, forgotten>>
Fail == /\ cleanup \in {"waiting", "scanning"}
        /\ cleanup' = "failed"
        /\ UNCHANGED <<phase, forgotten, privateCopy>>

Next == (\E w \in Writers: Begin(w) \/ Capture(w) \/ Incoming(w) \/ Finish(w) \/ Exit(w))
        \/ Forget \/ Acquire \/ Scan \/ Fail
Spec == Init /\ [][Next]_vars
TypeOK == /\ phase \in [Writers -> {"new", "admitted", "dirty", "clean", "done"}]
          /\ forgotten \in BOOLEAN
          /\ cleanup \in {"none", "waiting", "scanning", "done", "failed"}
          /\ privateCopy \in BOOLEAN
          /\ Cardinality(Active) <= 2
NoLatePrivateCopy == cleanup = "done" => ~privateCopy
=============================================================================

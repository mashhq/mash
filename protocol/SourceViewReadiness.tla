---------------------------- MODULE SourceViewReadiness ----------------------------
EXTENDS Naturals
CONSTANTS ReadGuard, WriteGuard
VARIABLES source, revision, documents, mark, captured, candidate
vars == <<source, revision, documents, mark, captured, candidate>>
States == {"pending", "unverified", "incomplete", "complete"}
Eligible(s) == s \in {"incomplete", "complete"}
Current == mark = revision /\ (ReadGuard => Eligible(source))

Init == /\ source = "complete" /\ revision = 1 /\ documents = 1
        /\ mark = 1 /\ captured = "complete" /\ candidate = 0

\* PostgreSQL changes its source certificate independently of the Qdrant stamp.
SourceChange(s) == /\ source' = s
                   /\ UNCHANGED <<revision, documents, mark, captured, candidate>>
Commit == /\ revision = 1 /\ revision' = 2
          /\ UNCHANGED <<source, documents, mark, captured, candidate>>
Build == /\ documents' = revision
         /\ UNCHANGED <<source, revision, mark, captured, candidate>>
\* Capture canonical eligibility and revision before the awaited index write.
Prepare == /\ candidate = 0 /\ documents = revision
           /\ (~WriteGuard \/ Eligible(source))
           /\ captured' = source /\ candidate' = revision
           /\ UNCHANGED <<source, revision, documents, mark>>
\* A delayed write can carry an older snapshot; read-time guards still apply.
Stamp == /\ candidate # 0 /\ mark' = candidate /\ candidate' = 0
         /\ UNCHANGED <<source, revision, documents, captured>>
Next == (\E s \in States: SourceChange(s)) \/ Commit \/ Build \/ Prepare \/ Stamp
Spec == Init /\ [][Next]_vars
TypeOK == /\ source \in States /\ captured \in States
          /\ revision \in 1..2 /\ documents \in 1..2
          /\ mark \in 1..2 /\ candidate \in 0..2
CurrentRequiresEligibleSource == Current => Eligible(source)
CertificationReadsEligibleSource == candidate # 0 => Eligible(captured)
=============================================================================

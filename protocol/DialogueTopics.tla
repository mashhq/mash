---------------------------- MODULE DialogueTopics ----------------------------
\* The database SHARE locks and the service roster read lock remain held from
\* comparison to COMMIT. Work outside that fence may become stale at any point.
EXTENDS Naturals, FiniteSets, TLC
CONSTANTS Builds, Revisions, HoldFence, CheckGeneration
VARIABLES revision, roster, forgotten, generation, snapshots, phase, owner,
          members, safePublication, monotonicGeneration
vars == <<revision, roster, forgotten, generation, snapshots, phase, owner,
          members, safePublication, monotonicGeneration>>

Certificate == [revision |-> revision, roster |-> roster,
                 forgotten |-> forgotten, generation |-> generation]
Init ==
  /\ revision = 0 /\ roster = 0 /\ forgotten = FALSE /\ generation = 0
  /\ snapshots = [b \in Builds |-> Certificate]
  /\ phase = [b \in Builds |-> "idle"] /\ owner = "none"
  /\ members = FALSE /\ safePublication = TRUE /\ monotonicGeneration = TRUE

Capture(b) ==
  /\ phase[b] = "idle"
  /\ snapshots' = [snapshots EXCEPT ![b] = Certificate]
  /\ phase' = [phase EXCEPT ![b] = "built"]
  /\ UNCHANGED <<revision, roster, forgotten, generation, owner, members,
                  safePublication, monotonicGeneration>>

Matches(b) ==
  /\ snapshots[b].revision = revision
  /\ snapshots[b].roster = roster
  /\ snapshots[b].forgotten = forgotten
  /\ (~CheckGeneration \/ snapshots[b].generation = generation)

Compare(b) ==
  /\ phase[b] = "built" /\ owner = "none" /\ Matches(b)
  /\ owner' = b /\ phase' = [phase EXCEPT ![b] = "checked"]
  /\ UNCHANGED <<revision, roster, forgotten, generation, snapshots, members,
                  safePublication, monotonicGeneration>>

Publish(b) ==
  /\ phase[b] = "checked" /\ owner = b
  /\ safePublication' = (safePublication /\ Matches(b))
  /\ monotonicGeneration' = (monotonicGeneration /\ snapshots[b].generation = generation)
  /\ generation' = snapshots[b].generation + 1
  /\ members' = ~snapshots[b].forgotten
  /\ owner' = "none" /\ phase' = [phase EXCEPT ![b] = "done"]
  /\ UNCHANGED <<revision, roster, forgotten, snapshots>>

\* Cancellation, failure and PostgreSQL rollback publish no prefix.
Abort(b) ==
  /\ phase[b] \in {"built", "checked"}
  /\ phase' = [phase EXCEPT ![b] = "done"]
  /\ owner' = IF owner = b THEN "none" ELSE owner
  /\ UNCHANGED <<revision, roster, forgotten, generation, snapshots, members,
                  safePublication, monotonicGeneration>>

MayWrite == owner = "none" \/ ~HoldFence
CanonicalWrite ==
  /\ MayWrite /\ revision < Revisions /\ revision' = revision + 1
  /\ UNCHANGED <<roster, forgotten, generation, snapshots, phase, owner, members,
                  safePublication, monotonicGeneration>>
RosterChange ==
  /\ MayWrite /\ roster = 0 /\ roster' = 1
  /\ UNCHANGED <<revision, forgotten, generation, snapshots, phase, owner, members,
                  safePublication, monotonicGeneration>>
Forget ==
  /\ MayWrite /\ ~forgotten /\ forgotten' = TRUE /\ members' = FALSE
  /\ UNCHANGED <<revision, roster, generation, snapshots, phase, owner,
                  safePublication, monotonicGeneration>>
Next ==
  \/ \E b \in Builds : Capture(b) \/ Compare(b) \/ Publish(b) \/ Abort(b)
  \/ CanonicalWrite \/ RosterChange \/ Forget
  \/ UNCHANGED vars

CertifiedAtPublication == safePublication
NoGenerationOverwrite == monotonicGeneration
NoResurrection == forgotten => ~members
====

------------------------- MODULE NativeShutdown -------------------------
EXTENDS Naturals
CONSTANT ForceKill
VARIABLES phase, databaseAlive, killed, ownerHeld, timedOut, reportedStopped
vars == <<phase, databaseAlive, killed, ownerHeld, timedOut, reportedStopped>>
Init == /\ phase = "serving" /\ databaseAlive = TRUE /\ killed = FALSE
        /\ ownerHeld = TRUE /\ timedOut = FALSE /\ reportedStopped = FALSE
\* The owner asks server, Insights and search to stop before PostgreSQL.
StopFrontends == /\ phase = "serving" /\ phase' = "checkpointing"
                 /\ UNCHANGED <<databaseAlive, killed, ownerHeld, timedOut, reportedStopped>>
\* Either the owner's grace or the command/manager's observation can expire.
\* The broken variant represents owner SIGKILL or supervisor escalation.
Deadline == /\ phase = "checkpointing" /\ ~timedOut
            /\ timedOut' = TRUE
            /\ killed' = ForceKill
            /\ databaseAlive' = IF ForceKill THEN FALSE ELSE databaseAlive
            /\ UNCHANGED <<phase, ownerHeld, reportedStopped>>
CheckpointFinishes == /\ phase = "checkpointing" /\ databaseAlive
                      /\ databaseAlive' = FALSE
                      /\ UNCHANGED <<phase, killed, ownerHeld, timedOut, reportedStopped>>
Reap == /\ phase = "checkpointing" /\ ~databaseAlive
        /\ phase' = "stopped" /\ ownerHeld' = FALSE
        /\ reportedStopped' = TRUE
        /\ UNCHANGED <<databaseAlive, killed, timedOut>>
Next == StopFrontends \/ Deadline \/ CheckpointFinishes \/ Reap
Spec == Init /\ [][Next]_vars
TypeOK == /\ phase \in {"serving", "checkpointing", "stopped"}
          /\ databaseAlive \in BOOLEAN /\ killed \in BOOLEAN
          /\ ownerHeld \in BOOLEAN /\ timedOut \in BOOLEAN
          /\ reportedStopped \in BOOLEAN
NeverKillCheckpoint == ~killed
OwnUntilExited == databaseAlive => ownerHeld
TruthfulStop == reportedStopped => ~databaseAlive
=============================================================================

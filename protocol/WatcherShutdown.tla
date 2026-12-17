-------------------------- MODULE WatcherShutdown --------------------------
EXTENDS Naturals
CONSTANTS WrongSignal, ForceKill, IgnoreDrain, TreatTransitionAsStopped
VARIABLES phase, watcherAlive, finished, lost, oldService
vars == <<phase, watcherAlive, finished, lost, oldService>>
\* One watcher already has an admitted pass when deployment asks it to stop.
Init == /\ phase = "running" /\ watcherAlive = TRUE
        /\ finished = FALSE /\ lost = FALSE /\ oldService = TRUE
RequestStop == /\ phase = "running" /\ phase' = "stopping"
               /\ watcherAlive' = ~WrongSignal /\ lost' = WrongSignal
               /\ UNCHANGED <<finished, oldService>>
\* Signal reception requests shutdown; it never cancels refresh().await.
Finish == /\ phase \in {"stopping", "timedout"} /\ watcherAlive
          /\ finished' = TRUE /\ watcherAlive' = FALSE
          /\ phase' = IF phase = "timedout" THEN "timedout" ELSE "drained"
          /\ UNCHANGED <<lost, oldService>>
\* Expiry ends only the controller's observation, not the supervised watcher.
Deadline == /\ phase = "stopping" /\ phase' = "timedout"
            /\ watcherAlive' = IF ForceKill THEN FALSE ELSE watcherAlive
            /\ lost' = (lost \/ ForceKill)
            /\ UNCHANGED <<finished, oldService>>
StopOld == /\ (phase = "drained" \/ (IgnoreDrain /\ phase \in {"stopping", "timedout"}))
           /\ oldService' = FALSE /\ phase' = "complete"
           /\ UNCHANGED <<watcherAlive, finished, lost>>
\* A subsequent controller must not misread is-active exit 3 (deactivating)
\* as inactive after the first controller's observation expired.
MisreadTransition == /\ TreatTransitionAsStopped
                     /\ phase \in {"stopping", "timedout"} /\ phase' = "drained"
                     /\ UNCHANGED <<watcherAlive, finished, lost, oldService>>
Next == RequestStop \/ Finish \/ Deadline \/ StopOld \/ MisreadTransition
Spec == Init /\ [][Next]_vars
TypeOK == /\ phase \in {"running", "stopping", "drained", "timedout", "complete"}
          /\ watcherAlive \in BOOLEAN /\ finished \in BOOLEAN
          /\ lost \in BOOLEAN /\ oldService \in BOOLEAN
AdmittedPassNeverKilled == ~lost
OldServiceUntilDrain == ~finished => oldService
=============================================================================

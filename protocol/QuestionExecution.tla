-------------------------- MODULE QuestionExecution --------------------------
\* One bounded question: two independent steps, a dependent step and a reduce.
\* Admission and hold release are atomic; network completion is a later action.
EXTENDS Naturals, FiniteSets
CONSTANTS IgnoreHolds, IgnoreInputs
VARIABLES state, held, spent, starts, stopped
vars == <<state, held, spent, starts, stopped>>
Jobs == 1..4
Budget == 5
Cost == 2
Inputs(s) == CASE s = 3 -> {1} [] s = 4 -> {2, 3} [] OTHER -> {}
Total(h) == h[1] + h[2] + h[3] + h[4]
Running == {s \in Jobs : state[s] = "running"}
Ready(s) == \A d \in Inputs(s): state[d] = "done"
Broken(s) == \E d \in Inputs(s): state[d] \in {"failed", "skipped"}
Fits(s) == spent + (IF IgnoreHolds THEN 0 ELSE Total(held)) + Cost
                  + (IF s = 4 THEN 0 ELSE 1) <= Budget

Init == /\ state = [s \in Jobs |-> "pending"]
        /\ held = [s \in Jobs |-> 0]
        /\ starts = [s \in Jobs |-> 0]
        /\ spent = 0 /\ stopped = FALSE

Start(s) == /\ state[s] = "pending" /\ ~stopped
            /\ Cardinality(Running) < 2
            /\ (IgnoreInputs \/ Ready(s)) /\ Fits(s)
            /\ state' = [state EXCEPT ![s] = "running"]
            /\ starts' = [starts EXCEPT ![s] = @ + 1]
            /\ held' = [held EXCEPT ![s] = Cost]
            /\ UNCHANGED <<spent, stopped>>

\* A successful response replaces its reservation with reported usage.
Finish(s) == /\ state[s] = "running"
             /\ \E actual \in 1..Cost: spent' = spent + actual
             /\ state' = [state EXCEPT ![s] = "done"]
             /\ held' = [held EXCEPT ![s] = 0]
             /\ UNCHANGED <<starts, stopped>>

\* Charge the full hold for an ambiguous failure, conservatively. Already
\* admitted siblings may finish, but no failed request is resubmitted.
Fail(s) == /\ state[s] = "running"
           /\ state' = [state EXCEPT ![s] = "failed"]
           /\ spent' = spent + held[s]
           /\ held' = [held EXCEPT ![s] = 0]
           /\ stopped' = TRUE /\ UNCHANGED starts

Skip(s) == /\ state[s] = "pending"
           /\ (stopped \/ Broken(s) \/ (Ready(s) /\ ~Fits(s)))
           /\ state' = [state EXCEPT ![s] = "skipped"]
           /\ UNCHANGED <<held, spent, starts, stopped>>
Cancel == /\ ~stopped /\ stopped' = TRUE
          /\ UNCHANGED <<state, held, spent, starts>>
Next == (\E s \in Jobs: Start(s) \/ Finish(s) \/ Fail(s) \/ Skip(s)) \/ Cancel
Spec == Init /\ [][Next]_vars

TypeOK == /\ state \in [Jobs -> {"pending", "running", "done", "failed", "skipped"}]
          /\ held \in [Jobs -> 0..Cost] /\ starts \in [Jobs -> 0..1]
          /\ spent \in Nat /\ stopped \in BOOLEAN
WithinBudget == spent + Total(held) <= Budget
InputsFinished == \A s \in Jobs: starts[s] = 1 => Ready(s)
BoundedConcurrency == Cardinality(Running) <= 2
NoRetries == \A s \in Jobs: starts[s] <= 1
=============================================================================

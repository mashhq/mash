---------------------------- MODULE SourceCoverage ----------------------------
EXTENDS Naturals, FiniteSets
CONSTANTS LatestScanOnly, IgnoreRetainedVersions
VARIABLE state
vars == <<state>>
Sources == {"old", "new", "other"}
Scopes == {{"old", "new"}, {"new"}, {"other"}}

\* Retained archives can carry any subset of sources with an older or unknown
\* interpreter version. Each must be replayed or authoritatively removed.
Init == \E stale \in SUBSET Sources:
    state = [active |-> FALSE, scope |-> {}, authoritative |-> FALSE,
             seen |-> {}, rejected |-> {}, unresolved |-> {},
             stale |-> stale, checked |-> FALSE, certified |-> FALSE]

Start(scope, authoritative) ==
    /\ ~state.active
    /\ state' = [state EXCEPT !.active = TRUE, !.scope = scope,
        !.authoritative = authoritative, !.seen = {}, !.checked = FALSE,
        !.certified = FALSE,
        !.rejected = IF LatestScanOnly THEN {} ELSE @]

\* Rejection state outlives the scan that found it. The independent unresolved
\* set records the obligation to repair, remove or authoritatively exclude it.
Reject(source) ==
    /\ state.active /\ source \in state.scope
    /\ state' = [state EXCEPT !.seen = @ \cup {source},
        !.rejected = @ \cup {source}, !.unresolved = @ \cup {source}]

\* Successful CommitSource or validated ObserveSource clears only this source.
Repair(source) ==
    /\ state.active /\ source \in state.scope
    /\ state' = [state EXCEPT !.seen = @ \cup {source},
        !.rejected = @ \ {source}, !.unresolved = @ \ {source},
        !.stale = @ \ {source}]

Finish(complete) ==
    /\ state.active
    /\ LET absent == IF complete /\ state.authoritative
                     THEN state.scope \ state.seen ELSE {}
           rejected == state.rejected \ absent
           stale == state.stale \ absent
       IN state' = [state EXCEPT !.active = FALSE, !.rejected = rejected,
           !.stale = stale,
           !.unresolved = @ \ absent, !.checked = TRUE,
           !.certified = complete /\ rejected = {}
                         /\ (IgnoreRetainedVersions \/ stale = {})]

Next == (\E scope \in Scopes, authoritative \in BOOLEAN: Start(scope, authoritative))
        \/ (\E source \in Sources: Reject(source) \/ Repair(source))
        \/ (\E complete \in BOOLEAN: Finish(complete))
Spec == Init /\ [][Next]_vars
TypeOK ==
    /\ state.active \in BOOLEAN /\ state.scope \subseteq Sources
    /\ state.authoritative \in BOOLEAN /\ state.seen \subseteq Sources
    /\ state.rejected \subseteq Sources /\ state.unresolved \subseteq Sources
    /\ state.stale \subseteq Sources
    /\ state.checked \in BOOLEAN /\ state.certified \in BOOLEAN
CompleteHasNoUnresolved ==
    state.checked /\ state.certified => state.unresolved = {}
CompleteHasCurrentSources ==
    state.checked /\ state.certified => state.stale = {}
=============================================================================

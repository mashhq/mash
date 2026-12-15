---------------------------- MODULE SourceCoverage ----------------------------
EXTENDS Naturals, FiniteSets
CONSTANTS LatestScanOnly, IgnoreRetainedVersions, LatestDiscoveryOnly
VARIABLE state
vars == <<state>>
Sources == {"old", "new"} \cup {"other"}
Providers == {"a", "b"}
Of(p) == IF p = "a" THEN {"old", "new"} ELSE {"other"}
Provider(scope) == IF scope \subseteq Of("a") THEN "a" ELSE "b"
\* A whole scan reads an agent's configured range; a recent one (an explicit
\* --since-days) a narrower range; a sessions one only the files that hold
\* named sessions, and is never authoritative.
Kinds == {"whole", "recent", "sessions"}
ScopesOf(kind) ==
    CASE kind = "whole" -> {Of("a"), Of("b")}
      [] kind = "recent" -> {{"new"}}
      [] kind = "sessions" -> {{"old"}, {"new"}, {"other"}}

\* Retained archives can carry any subset of sources with an older or unknown
\* interpreter version. Each must be replayed or authoritatively removed. Any
\* agent's last whole scan may have been incomplete; what it may have missed
\* is unknown, so every source of that agent may be undiscovered.
Init == \E stale \in SUBSET Sources, open \in SUBSET Providers:
    state = [active |-> FALSE, scope |-> {}, authoritative |-> FALSE,
             kind |-> "whole", seen |-> {}, rejected |-> {}, unresolved |-> {},
             stale |-> stale, checked |-> FALSE, certified |-> FALSE,
             missed |-> UNION {Of(p) : p \in open},
             wholeOpen |-> open, narrowOpen |-> {}, latestOpen |-> open]

Start(kind, scope, authoritative) ==
    /\ ~state.active
    /\ kind = "sessions" => ~authoritative
    /\ state' = [state EXCEPT !.active = TRUE, !.scope = scope, !.kind = kind,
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

\* `missed` is what discovery may not have found: an incomplete scan may have
\* missed anything in its scope it did not see; a complete whole or recent
\* scan found everything in its scope, a complete sessions scan only what it
\* saw. Coverage keeps each agent's last whole scan open while incomplete,
\* and any narrower incomplete scan after it open until the next whole one.
Finish(complete) ==
    /\ state.active
    /\ LET p == Provider(state.scope)
           absent == IF complete /\ state.authoritative
                     THEN state.scope \ state.seen ELSE {}
           rejected == state.rejected \ absent
           stale == state.stale \ absent
           missed == IF ~complete
                     THEN (state.missed \ state.seen) \cup (state.scope \ state.seen)
                     ELSE IF state.kind = "sessions"
                          THEN state.missed \ state.seen
                          ELSE state.missed \ state.scope
           whole == state.kind = "whole"
           wholeOpen == IF ~whole THEN state.wholeOpen
                        ELSE IF complete THEN state.wholeOpen \ {p}
                        ELSE state.wholeOpen \cup {p}
           narrowOpen == IF whole THEN state.narrowOpen \ {p}
                         ELSE IF complete THEN state.narrowOpen
                         ELSE state.narrowOpen \cup {p}
           latestOpen == IF complete THEN state.latestOpen \ {p}
                         ELSE state.latestOpen \cup {p}
           open == IF LatestDiscoveryOnly THEN latestOpen
                   ELSE wholeOpen \cup narrowOpen
       IN state' = [state EXCEPT !.active = FALSE, !.rejected = rejected,
           !.stale = stale, !.missed = missed,
           !.wholeOpen = wholeOpen, !.narrowOpen = narrowOpen,
           !.latestOpen = latestOpen,
           !.unresolved = @ \ absent, !.checked = TRUE,
           !.certified = open = {} /\ rejected = {}
                         /\ (IgnoreRetainedVersions \/ stale = {})]

Next == (\E kind \in Kinds, authoritative \in BOOLEAN:
            \E scope \in ScopesOf(kind): Start(kind, scope, authoritative))
        \/ (\E source \in Sources: Reject(source) \/ Repair(source))
        \/ (\E complete \in BOOLEAN: Finish(complete))
Spec == Init /\ [][Next]_vars
TypeOK ==
    /\ state.active \in BOOLEAN /\ state.scope \subseteq Sources
    /\ state.authoritative \in BOOLEAN /\ state.kind \in Kinds
    /\ state.seen \subseteq Sources
    /\ state.rejected \subseteq Sources /\ state.unresolved \subseteq Sources
    /\ state.stale \subseteq Sources /\ state.missed \subseteq Sources
    /\ state.wholeOpen \subseteq Providers /\ state.narrowOpen \subseteq Providers
    /\ state.latestOpen \subseteq Providers
    /\ state.checked \in BOOLEAN /\ state.certified \in BOOLEAN
CompleteHasNoUnresolved ==
    state.checked /\ state.certified => state.unresolved = {}
CompleteHasCurrentSources ==
    state.checked /\ state.certified => state.stale = {}
CompleteHasDiscoveredSources ==
    state.checked /\ state.certified => state.missed = {}
=============================================================================

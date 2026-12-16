------------------------------ MODULE CommitCertify -----------------------------
\* Certification follows the PostgreSQL commit. Concurrent captured projection
\* metadata can reach the per-machine views write lock in either order.
\*
\* Guard = TRUE preserves the newer input marker. Store::certify also merges
\* matching per-chat evidence, modeled separately by CoverageMerge.
\* StampFromInput = TRUE stamps only the revision the views were built from; the
\* shipped code does this. FALSE is the historical shape that stamped whatever
\* head certification happened to read, so a slow certification claimed a newer
\* revision while serving older content.
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS Revisions, Guard, StampFromInput

VARIABLES history, pending, content, input, stamp

vars == <<history, pending, content, input, stamp>>

TypeOK ==
  /\ history \in Revisions \union {0}
  /\ pending \in SUBSET Revisions
  /\ content \in SUBSET Revisions
  /\ input \in Revisions \union {0}
  /\ stamp \in Revisions \union {0}

ChatOf(r) == IF r = 0 THEN {} ELSE {r}

Init ==
  /\ history = 0
  /\ pending = {}
  /\ content = {}
  /\ input = 0
  /\ stamp = 0

Commit(r) ==
  /\ r \in Revisions
  /\ r > history
  /\ history' = r
  /\ UNCHANGED <<pending, content, input, stamp>>

CertifyStart(r) ==
  /\ r \in Revisions
  /\ r <= history
  /\ r \notin pending
  /\ pending' = pending \union {r}
  /\ UNCHANGED <<history, content, input, stamp>>

CertifyFinish(r) ==
  /\ r \in pending
  /\ pending' = pending \ {r}
  /\ IF Guard /\ input > r
     THEN UNCHANGED <<content, input, stamp>>
     ELSE /\ content' = ChatOf(r)
          /\ input' = r
          /\ stamp' = IF StampFromInput THEN r ELSE history
  /\ UNCHANGED history

Next ==
  \/ \E r \in Revisions : Commit(r) \/ CertifyStart(r) \/ CertifyFinish(r)
  \/ UNCHANGED vars

\* Views must never claim the current head while holding another revision's chats.
NoStaleContent ==
  stamp = history => content = ChatOf(history)

====

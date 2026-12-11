------------------------------ MODULE Records ------------------------------
EXTENDS Naturals, FiniteSets, TLC
CONSTANTS ReceiptAtomic, RevisionGuard, ReviewGuard
VARIABLES revision, receipts, executions, staged, forgotten, text,
          seen, reviews, reviewed
vars == <<revision, receipts, executions, staged, forgotten, text,
          seen, reviews, reviewed>>
None == 9
Ops == {"one", "two"}
Init == /\ revision = 0
        /\ receipts = {}
        /\ executions = [op \in Ops |-> 0]
        /\ staged = {}
        /\ forgotten = FALSE
        /\ text = TRUE
        /\ seen = None
        /\ reviews = {}
        /\ reviewed = FALSE

\* Both clients read revision zero; their later writes must compare inside
\* the committing PostgreSQL transaction, under the machine row lock.
Prepare(op) == /\ op \notin staged
               /\ staged' = staged \cup {op}
               /\ UNCHANGED <<revision, receipts, executions, forgotten, text, seen, reviews, reviewed>>
Commit(op) == /\ op \in staged
              /\ op \notin receipts
              /\ ~forgotten
              /\ (~RevisionGuard \/ revision = 0)
              /\ executions[op] < 2
              /\ revision' = revision + 1
              /\ executions' = [executions EXCEPT ![op] = @ + 1]
              /\ receipts' = IF ReceiptAtomic THEN receipts \cup {op} ELSE receipts
              /\ staged' = staged \ {op}
              /\ UNCHANGED <<forgotten, text, seen, reviews, reviewed>>
\* Response loss after commit is represented by preparing the same op again.
Retry(op) == /\ op \in staged /\ op \in receipts
             /\ staged' = staged \ {op}
             /\ UNCHANGED <<revision, receipts, executions, forgotten, text, seen, reviews, reviewed>>
Crash(op) == /\ op \in staged
             /\ staged' = staged \ {op}
             /\ UNCHANGED <<revision, receipts, executions, forgotten, text, seen, reviews, reviewed>>
\* Forgetting removes the record's reviews with its revisions.
Forget == /\ ~forgotten
          /\ forgotten' = TRUE
          /\ text' = FALSE
          /\ reviews' = {}
          /\ UNCHANGED <<revision, receipts, executions, staged, seen, reviewed>>
\* A second writer: another machine reads the record and states the revision
\* the person saw. Its review commits under the owner's machine row lock, so
\* it is one step against the owner's Commit, and compares the stated
\* revision inside that transaction. A review row holds the revision it
\* names and the revision the record was at when the row was written.
Observe == /\ seen = None /\ ~reviewed
           /\ seen' = revision
           /\ UNCHANGED <<revision, receipts, executions, staged, forgotten, text, reviews, reviewed>>
Review == /\ seen # None /\ ~reviewed
          /\ ~forgotten
          /\ (~ReviewGuard \/ seen = revision)
          /\ reviews' = reviews \cup {[named |-> seen, at |-> revision]}
          /\ reviewed' = TRUE
          /\ UNCHANGED <<revision, receipts, executions, staged, forgotten, text, seen>>
\* The refusal of a stale review leaves nothing; the person rereads.
Refuse == /\ seen # None /\ ~reviewed
          /\ (forgotten \/ seen # revision)
          /\ seen' = None
          /\ UNCHANGED <<revision, receipts, executions, staged, forgotten, text, reviews, reviewed>>
Next == (\E op \in Ops: Prepare(op) \/ Commit(op) \/ Retry(op) \/ Crash(op))
        \/ Forget \/ Observe \/ Review \/ Refuse
Spec == Init /\ [][Next]_vars
TypeOK == /\ revision \in 0..4
          /\ receipts \subseteq Ops
          /\ executions \in [Ops -> 0..2]
          /\ staged \subseteq Ops
          /\ forgotten \in BOOLEAN /\ text \in BOOLEAN
          /\ seen \in 0..4 \cup {None}
          /\ reviews \subseteq [named: 0..4, at: 0..4]
          /\ reviewed \in BOOLEAN
CompleteReceipt == \A op \in Ops: executions[op] > 0 => op \in receipts
SingleSuccessor == executions["one"] + executions["two"] <= 1
AtMostOnce == \A op \in Ops: executions[op] <= 1
ForgottenHasNoText == forgotten => ~text
\* Every review that was acknowledged named the revision that was current
\* when it committed, so the decision took effect on what the person saw.
EffectiveReviewNamesCurrentRevision == \A r \in reviews: r.named = r.at
ForgottenHasNoReviews == forgotten => reviews = {}
=============================================================================

----------------------- MODULE AnalyticsAuthorization -----------------------
EXTENDS Naturals, FiniteSets, TLC
CONSTANTS BackendGuard, TransactionGuard, DeadlineGuard,
          ExactCleanupGuard, SnapshotOrderGuard

Sessions == {1, 2}
Scopes == {<<"group-a", "node-a">>, <<"group-a", "node-b">>,
           <<"group-b", "node-a">>}
NoScope == <<"none", "none">>
Empty == [backend |-> 0, transaction |-> 0, request |-> 0,
          scope |-> NoScope, expires |-> 0]
Phases == {"idle", "begun", "installed", "ready", "raw", "closing", "closed"}

VARIABLES phase, backend, transaction, request, scope, deadline,
          context, snapshot, captured, pending, now, unsafeRead, missingRead
vars == <<phase, backend, transaction, request, scope, deadline,
          context, snapshot, captured, pending, now, unsafeRead, missingRead>>

Init == /\ phase = [s \in Sessions |-> "idle"]
        /\ backend = [s \in Sessions |-> 1]
        /\ transaction = [s \in Sessions |-> 0]
        /\ request = [s \in Sessions |-> 0]
        /\ scope = [s \in Sessions |-> NoScope]
        /\ deadline = [s \in Sessions |-> 0]
        /\ context = [s \in Sessions |-> Empty]
        /\ snapshot = [s \in Sessions |-> Empty]
        /\ captured = [s \in Sessions |-> FALSE]
        /\ pending = {}
        /\ now = 0
        /\ unsafeRead = FALSE /\ missingRead = FALSE

\* Two total requests include either concurrent sessions or a cancelled
\* request followed by reuse of its backend PID. Each PID has two epochs.
Begin(s, selected) ==
    /\ phase[s] = "idle" /\ transaction[s] < 2
    /\ request[1] + request[2] < 2
    /\ transaction' = [transaction EXCEPT ![s] = @ + 1]
    /\ request' = [request EXCEPT ![s] = @ + 1]
    /\ scope' = [scope EXCEPT ![s] = selected]
    /\ phase' = [phase EXCEPT ![s] = "begun"]
    /\ captured' = [captured EXCEPT ![s] = FALSE]
    /\ snapshot' = [snapshot EXCEPT ![s] = Empty]
    /\ UNCHANGED <<backend, deadline, context, pending, now, unsafeRead, missingRead>>

\* A separate owner transaction commits this row before the reader takes
\* its first repeatable-read snapshot. The role cannot write the context.
Install(s) ==
    /\ phase[s] = "begun"
    /\ context' = [context EXCEPT ![s] =
         [backend |-> backend[s], transaction |-> transaction[s],
          request |-> request[s], scope |-> scope[s], expires |-> now + 1]]
    /\ deadline' = [deadline EXCEPT ![s] = now + 1]
    /\ phase' = [phase EXCEPT ![s] = "installed"]
    /\ UNCHANGED <<backend, transaction, request, scope, snapshot, captured,
                    pending, now, unsafeRead, missingRead>>

EarlySnapshot(s) ==
    /\ ~SnapshotOrderGuard /\ phase[s] = "begun" /\ ~captured[s]
    /\ snapshot' = [snapshot EXCEPT ![s] = context[s]]
    /\ captured' = [captured EXCEPT ![s] = TRUE]
    /\ UNCHANGED <<phase, backend, transaction, request, scope, deadline,
                    context, pending, now, unsafeRead, missingRead>>

Prepare(s) ==
    /\ phase[s] = "installed"
    /\ snapshot' = [snapshot EXCEPT ![s] =
                      IF captured[s] THEN @ ELSE context[s]]
    /\ captured' = [captured EXCEPT ![s] = TRUE]
    /\ phase' = [phase EXCEPT ![s] = "ready"]
    /\ UNCHANGED <<backend, transaction, request, scope, deadline, context,
                    pending, now, unsafeRead, missingRead>>

Permitted(s) == /\ snapshot[s].request # 0
               /\ (~BackendGuard \/ snapshot[s].backend = backend[s])
               /\ (~TransactionGuard \/ snapshot[s].transaction = transaction[s])
               /\ (~DeadlineGuard \/ now < snapshot[s].expires)

Read(s) ==
    /\ phase[s] \in {"ready", "raw"}
    /\ unsafeRead' = (unsafeRead \/ (Permitted(s) /\
         (phase[s] # "ready" \/ snapshot[s].scope # scope[s]
          \/ snapshot[s].backend # backend[s]
          \/ snapshot[s].transaction # transaction[s]
          \/ now >= snapshot[s].expires)))
    /\ missingRead' = (missingRead \/
         (phase[s] = "ready" /\ now < deadline[s] /\ ~Permitted(s)))
    /\ UNCHANGED <<phase, backend, transaction, request, scope, deadline,
                    context, snapshot, captured, pending, now>>

\* Direct SQL bypassing the application guard can begin another transaction.
\* Neither a new transaction nor a reconnected PID inherits authorization.
RawTransaction(s) ==
    /\ phase[s] \in {"idle", "ready"} /\ transaction[s] < 2
    /\ transaction' = [transaction EXCEPT ![s] = @ + 1]
    /\ phase' = [phase EXCEPT ![s] = "raw"]
    /\ snapshot' = [snapshot EXCEPT ![s] = context[s]]
    /\ captured' = [captured EXCEPT ![s] = TRUE]
    /\ UNCHANGED <<backend, request, scope, deadline, context, pending,
                    now, unsafeRead, missingRead>>

\* ROLLBACK and owner cleanup are different durable boundaries. The normal
\* pool return happens only after both complete.
Rollback(s) ==
    /\ phase[s] \in {"ready", "raw"}
    /\ phase' = [phase EXCEPT ![s] = "closing"]
    /\ UNCHANGED <<backend, transaction, request, scope, deadline, context,
                    snapshot, captured, pending, now, unsafeRead, missingRead>>

Finish(s) ==
    /\ phase[s] = "closing"
    /\ context' = [context EXCEPT ![s] =
         IF @.request = request[s] THEN Empty ELSE @]
    /\ phase' = [phase EXCEPT ![s] = "idle"]
    /\ UNCHANGED <<backend, transaction, request, scope, deadline, snapshot,
                    captured, pending, now, unsafeRead, missingRead>>

\* Cancellation closes the reader connection before pool reuse. Cleanup can
\* be delayed indefinitely. A process crash may omit the cleanup entirely.
Cancel(s, schedule) ==
    /\ phase[s] \in {"begun", "installed", "ready", "raw", "closing"}
    /\ phase' = [phase EXCEPT ![s] = "closed"]
    /\ pending' = IF schedule /\ request[s] # 0
                  THEN pending \cup {<<s, request[s]>>} ELSE pending
    /\ UNCHANGED <<backend, transaction, request, scope, deadline, context,
                    snapshot, captured, now, unsafeRead, missingRead>>

Reconnect(s) ==
    /\ phase[s] = "closed" /\ backend[s] < 2
    /\ backend' = [backend EXCEPT ![s] = @ + 1]
    /\ transaction' = [transaction EXCEPT ![s] = 0]
    /\ phase' = [phase EXCEPT ![s] = "idle"]
    /\ UNCHANGED <<request, scope, deadline, context, snapshot, captured,
                    pending, now, unsafeRead, missingRead>>

Cleanup(s, nonce) ==
    /\ <<s, nonce>> \in pending
    /\ pending' = pending \ {<<s, nonce>>}
    /\ context' = [context EXCEPT ![s] =
         IF ~ExactCleanupGuard \/ @.request = nonce THEN Empty ELSE @]
    /\ UNCHANGED <<phase, backend, transaction, request, scope, deadline,
                    snapshot, captured, now, unsafeRead, missingRead>>

Tick == /\ now < 2 /\ now' = now + 1
        /\ UNCHANGED <<phase, backend, transaction, request, scope, deadline,
                        context, snapshot, captured, pending, unsafeRead, missingRead>>

Expire(s) ==
    /\ context[s].request # 0 /\ now >= context[s].expires
    /\ context' = [context EXCEPT ![s] = Empty]
    /\ UNCHANGED <<phase, backend, transaction, request, scope, deadline,
                    snapshot, captured, pending, now, unsafeRead, missingRead>>

Next == Tick \/ \E s \in Sessions:
    (\E selected \in Scopes: Begin(s, selected)) \/ Install(s) \/
    EarlySnapshot(s) \/ Prepare(s) \/ Read(s) \/ RawTransaction(s) \/
    Rollback(s) \/ Finish(s) \/ (\E schedule \in BOOLEAN: Cancel(s, schedule)) \/
    Reconnect(s) \/ Expire(s) \/ (\E nonce \in 1..2: Cleanup(s, nonce))

Spec == Init /\ [][Next]_vars
TypeOK == /\ phase \in [Sessions -> Phases]
          /\ backend \in [Sessions -> 1..2]
          /\ transaction \in [Sessions -> 0..2]
          /\ request \in [Sessions -> 0..2]
          /\ scope \in [Sessions -> Scopes \cup {NoScope}]
          /\ deadline \in [Sessions -> 0..3]
          /\ captured \in [Sessions -> BOOLEAN]
          /\ pending \subseteq Sessions \X (1..2)
          /\ now \in 0..2 /\ unsafeRead \in BOOLEAN /\ missingRead \in BOOLEAN
NoScopeLeak == ~unsafeRead
ReadyCanRead == ~missingRead
InstalledContextPresent == \A s \in Sessions:
    (phase[s] = "installed" /\ now < deadline[s]) => context[s].request = request[s]
=============================================================================

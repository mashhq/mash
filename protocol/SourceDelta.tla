---------------------------- MODULE SourceDelta ----------------------------
\* A source sent as a delta against the base the client kept (GitHub #351).
\* The client reads its native source, keeps the base of its last applied
\* commit, and sends either the whole source or the messages after a prefix
\* of that base. The service applies a delta only if it still holds that
\* prefix, else rejects it; the client answers a rejected delta with the
\* whole source. Other writers forget the chat or remove the source.
EXTENDS Naturals, Sequences, FiniteSets
CONSTANTS NoBaseCheck, BaseAtSend, MaxReads
VARIABLES native, reads, removed, held, expected, forgotten, applied,
          base, acked, job, jobs, wire, reply, receipts, stable
vars == <<native, reads, removed, held, expected, forgotten, applied,
          base, acked, job, jobs, wire, reply, receipts, stable>>

Msgs == {"a", "b"}
Seqs == {<<>>} \cup {<<m>> : m \in Msgs} \cup {<<m, n>> : m, n \in Msgs}
None == <<"none">>
\* The first read, then for each later read and the one removal a rejected
\* delta and the whole source.
MaxJobs == 2 * MaxReads + 3
NoJob == [id |-> 0, delta |-> FALSE, base |-> <<>>, whole |-> <<>>]
IsPrefix(p, s) == Len(p) <= Len(s) /\ SubSeq(s, 1, Len(p)) = p
Jobs == [id : 0..MaxJobs, delta : BOOLEAN, base : Seqs, whole : Seqs]

Init == /\ native \in Seqs /\ reads = 0 /\ removed = FALSE
        /\ held = <<>> /\ expected = <<>> /\ forgotten = FALSE /\ applied = {}
        /\ base = None /\ acked = None /\ job = NoJob /\ jobs = 0
        /\ wire = NoJob /\ reply = 0
        /\ receipts = [id \in 1..MaxJobs |-> "missing"] /\ stable = FALSE

\* The agent writes to its history: append, rewrite or rewind.
Read == /\ ~stable /\ reads < MaxReads /\ native' \in Seqs /\ reads' = reads + 1
        /\ UNCHANGED <<removed, held, expected, forgotten, applied, base, acked, job,
                       jobs, wire, reply, receipts, stable>>

\* Capture seals a job: a delta when a non-empty prefix of the kept base
\* still begins the source (the client compares chain values), else whole.
Capture == /\ job = NoJob /\ jobs < MaxJobs /\ native # acked
           /\ \E delta \in BOOLEAN, prefix \in Seqs :
                /\ delta => (base # None /\ prefix # <<>> /\ IsPrefix(prefix, base)
                             /\ IsPrefix(prefix, native))
                /\ ~delta => prefix = <<>>
                /\ job' = [id |-> jobs + 1, delta |-> delta, base |-> prefix,
                           whole |-> native]
           /\ jobs' = jobs + 1
           /\ base' = IF BaseAtSend THEN native ELSE base
           /\ UNCHANGED <<native, reads, removed, held, expected, forgotten, applied,
                          acked, wire, reply, receipts, stable>>

Send == /\ job # NoJob /\ wire = NoJob /\ reply = 0 /\ wire' = job
        /\ UNCHANGED <<native, reads, removed, held, expected, forgotten, applied, base,
                       acked, job, jobs, reply, receipts, stable>>

\* One transaction: the base check, the change and the receipt commit
\* together. A forgotten chat discards what is sent, delta or not.
Holds(j) == IsPrefix(j.base, held)
Apply == /\ wire # NoJob /\ receipts[wire.id] = "missing"
         /\ LET ok == forgotten \/ ~wire.delta \/ NoBaseCheck \/ Holds(wire)
                kept == IF Len(wire.base) <= Len(held)
                        THEN SubSeq(held, 1, Len(wire.base)) ELSE held
                tail == SubSeq(wire.whole, Len(wire.base) + 1, Len(wire.whole))
            IN /\ held' = IF forgotten \/ ~ok THEN held
                          ELSE IF wire.delta THEN kept \o tail ELSE wire.whole
               /\ expected' = IF forgotten \/ ~ok THEN expected ELSE wire.whole
               /\ applied' = IF ok /\ ~forgotten THEN applied \cup {wire.whole} ELSE applied
               /\ receipts' = [receipts EXCEPT ![wire.id] = IF ok THEN "applied" ELSE "rejected"]
               /\ reply' = wire.id
         /\ wire' = NoJob
         /\ UNCHANGED <<native, reads, removed, forgotten, base, acked, job, jobs, stable>>

\* A resent command is answered from its receipt and changes nothing.
Replay == /\ wire # NoJob /\ receipts[wire.id] # "missing"
          /\ reply' = wire.id /\ wire' = NoJob
          /\ UNCHANGED <<native, reads, removed, held, expected, forgotten, applied, base,
                         acked, job, jobs, receipts, stable>>

\* The receipt is persisted, then the base: kept on applied, dropped on
\* anything else, after which the source is captured whole.
Acknowledge == /\ reply # 0 /\ job # NoJob /\ reply = job.id
               /\ base' = IF receipts[reply] = "applied" THEN job.whole ELSE None
               /\ acked' = IF receipts[reply] = "applied" THEN job.whole ELSE acked
               /\ job' = NoJob /\ reply' = 0
               /\ UNCHANGED <<native, reads, removed, held, expected, forgotten, applied,
                              jobs, wire, receipts, stable>>

\* A lost connection or a stopped process: the sealed job stays queued.
Crash == /\ ~stable /\ (wire # NoJob \/ reply # 0)
         /\ wire' = NoJob /\ reply' = 0
         /\ UNCHANGED <<native, reads, removed, held, expected, forgotten, applied, base,
                        acked, job, jobs, receipts, stable>>

Forget == /\ ~stable /\ ~forgotten /\ forgotten' = TRUE
          /\ held' = <<>> /\ expected' = <<>>
          /\ UNCHANGED <<native, reads, removed, applied, base, acked, job, jobs, wire,
                         reply, receipts, stable>>

\* A complete scan that no longer finds the source removes it: a command of
\* the same client's queue, so between its jobs. Its checkpoint goes; the
\* base file stays, and no longer holds.
Remove == /\ ~stable /\ ~removed /\ job = NoJob /\ held # <<>>
          /\ removed' = TRUE /\ held' = <<>> /\ expected' = <<>>
          /\ acked' = None
          /\ UNCHANGED <<native, reads, forgotten, applied, base, job, jobs,
                         wire, reply, receipts, stable>>

Stabilize == /\ ~stable /\ stable' = TRUE
             /\ UNCHANGED <<native, reads, removed, held, expected, forgotten, applied,
                            base, acked, job, jobs, wire, reply, receipts>>

Next == Read \/ Capture \/ Send \/ Apply \/ Replay \/ Acknowledge \/ Crash
        \/ Forget \/ Remove \/ Stabilize
Spec == Init /\ [][Next]_vars /\ WF_vars(Capture) /\ WF_vars(Send)
        /\ WF_vars(Apply) /\ WF_vars(Replay) /\ WF_vars(Acknowledge)

TypeOK == /\ native \in Seqs /\ held \in Seqs /\ expected \in Seqs
          /\ forgotten \in BOOLEAN /\ applied \subseteq Seqs
          /\ base \in Seqs \cup {None} /\ acked \in Seqs \cup {None}
          /\ job \in Jobs /\ wire \in Jobs /\ reply \in 0..MaxJobs
          /\ receipts \in [1..MaxJobs -> {"missing", "applied", "rejected"}]

\* The service holds exactly what sending every source whole would hold.
Equivalent == held = expected
TombstoneWins == forgotten => held = <<>>
\* A kept base was once applied, or is of a forgotten chat, whose commits
\* are all discarded: a lost acknowledgement never becomes one.
BaseWasApplied == base # None => (base \in applied \/ forgotten)
\* Once nothing else happens, the service holds what the agent wrote.
Converges == (stable /\ ~forgotten /\ native # acked) ~> (forgotten \/ held = native)
=============================================================================

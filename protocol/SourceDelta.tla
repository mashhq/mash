---------------------------- MODULE SourceDelta ----------------------------
\* A source sent as a delta against the base the client kept (GitHub #351).
\* The client reads its native source, keeps the base of its last applied
\* commit, and sends either the whole source or the messages after a prefix
\* of that base. The service applies a delta only if it still holds that
\* prefix, else rejects it; the client answers a rejected delta with the
\* whole source. Other writers forget the chat or remove the source.
\* A Claude Code source also has lineage, a set of entries: with a delta the
\* client sends only entries its kept base lacks, when it lost none, and the
\* service applies them and rejects the commit unless its lineage then is
\* the client's whole lineage.
EXTENDS Naturals, Sequences, FiniteSets
CONSTANTS NoBaseCheck, BaseAtSend, MaxReads, LooseLineage, NoLineageCheck
VARIABLES native, reads, removed, held, expected, forgotten, applied,
          base, acked, job, jobs, wire, reply, receipts, stable,
          nativeL, heldL, expectedL, baseL
vars == <<native, reads, removed, held, expected, forgotten, applied,
          base, acked, job, jobs, wire, reply, receipts, stable,
          nativeL, heldL, expectedL, baseL>>
Lineages == SUBSET {"x", "y"}
NoLineage == {"none"}

Msgs == {"a", "b"}
Seqs == {<<>>} \cup {<<m>> : m \in Msgs} \cup {<<m, n>> : m, n \in Msgs}
None == <<"none">>
\* The first read, then for each later read and the one removal a rejected
\* delta and the whole source.
MaxJobs == 2 * MaxReads + 3
NoJob == [id |-> 0, delta |-> FALSE, base |-> <<>>, whole |-> <<>>,
          ldelta |-> FALSE, lineage |-> {}, wholeL |-> {}]
IsPrefix(p, s) == Len(p) <= Len(s) /\ SubSeq(s, 1, Len(p)) = p
Jobs == [id : 0..MaxJobs, delta : BOOLEAN, base : Seqs, whole : Seqs,
         ldelta : BOOLEAN, lineage : Lineages, wholeL : Lineages]

Init == /\ native \in Seqs /\ reads = 0 /\ removed = FALSE
        /\ held = <<>> /\ expected = <<>> /\ forgotten = FALSE /\ applied = {}
        /\ base = None /\ acked = None /\ job = NoJob /\ jobs = 0
        /\ wire = NoJob /\ reply = 0
        /\ receipts = [id \in 1..MaxJobs |-> "missing"] /\ stable = FALSE
        /\ nativeL \in Lineages /\ heldL = {} /\ expectedL = {} /\ baseL = NoLineage

\* The agent writes to its history: append, rewrite or rewind.
Read == /\ ~stable /\ reads < MaxReads /\ native' \in Seqs /\ reads' = reads + 1
        /\ nativeL' \in Lineages
        /\ UNCHANGED <<removed, held, expected, forgotten, applied, base, acked, job,
                       jobs, wire, reply, receipts, stable, heldL, expectedL, baseL>>

\* Capture seals a job: a delta when a non-empty prefix of the kept base
\* still begins the source (the client compares chain values), else whole.
Capture == /\ job = NoJob /\ jobs < MaxJobs /\ (native # acked \/ baseL # nativeL)
           /\ \E delta \in BOOLEAN, prefix \in Seqs, ldelta \in BOOLEAN :
                /\ delta => (base # None /\ prefix # <<>> /\ IsPrefix(prefix, base)
                             /\ IsPrefix(prefix, native))
                /\ ~delta => prefix = <<>>
                /\ ldelta => (delta /\ baseL # NoLineage
                              /\ (LooseLineage \/ baseL \subseteq nativeL))
                /\ job' = [id |-> jobs + 1, delta |-> delta, base |-> prefix,
                           whole |-> native, ldelta |-> ldelta,
                           lineage |-> IF ldelta THEN nativeL \ baseL ELSE nativeL,
                           wholeL |-> nativeL]
           /\ jobs' = jobs + 1
           /\ base' = IF BaseAtSend THEN native ELSE base
           /\ UNCHANGED <<native, reads, removed, held, expected, forgotten, applied,
                          acked, wire, reply, receipts, stable, nativeL, heldL, expectedL, baseL>>

Send == /\ job # NoJob /\ wire = NoJob /\ reply = 0 /\ wire' = job
        /\ UNCHANGED <<native, reads, removed, held, expected, forgotten, applied, base,
                       acked, job, jobs, reply, receipts, stable, nativeL, heldL, expectedL, baseL>>

\* One transaction: the base check, the change and the receipt commit
\* together. A forgotten chat discards what is sent, delta or not.
Holds(j) == IsPrefix(j.base, held)
Apply == /\ wire # NoJob /\ receipts[wire.id] = "missing"
         /\ LET lineage == IF wire.ldelta THEN heldL \cup wire.lineage ELSE wire.wholeL
                ok == forgotten \/ ((~wire.delta \/ NoBaseCheck \/ Holds(wire))
                                    /\ (~wire.ldelta \/ NoLineageCheck \/ lineage = wire.wholeL))
                kept == IF Len(wire.base) <= Len(held)
                        THEN SubSeq(held, 1, Len(wire.base)) ELSE held
                tail == SubSeq(wire.whole, Len(wire.base) + 1, Len(wire.whole))
            IN /\ held' = IF forgotten \/ ~ok THEN held
                          ELSE IF wire.delta THEN kept \o tail ELSE wire.whole
               /\ expected' = IF forgotten \/ ~ok THEN expected ELSE wire.whole
               /\ heldL' = IF forgotten \/ ~ok THEN heldL ELSE lineage
               /\ expectedL' = IF forgotten \/ ~ok THEN expectedL ELSE wire.wholeL
               /\ applied' = IF ok /\ ~forgotten THEN applied \cup {wire.whole} ELSE applied
               /\ receipts' = [receipts EXCEPT ![wire.id] = IF ok THEN "applied" ELSE "rejected"]
               /\ reply' = wire.id
         /\ wire' = NoJob
         /\ UNCHANGED <<native, reads, removed, forgotten, base, acked, job, jobs, stable,
                        nativeL, baseL>>

\* A resent command is answered from its receipt and changes nothing.
Replay == /\ wire # NoJob /\ receipts[wire.id] # "missing"
          /\ reply' = wire.id /\ wire' = NoJob
          /\ UNCHANGED <<native, reads, removed, held, expected, forgotten, applied, base,
                         acked, job, jobs, receipts, stable, nativeL, heldL, expectedL, baseL>>

\* One transaction records the receipt and the base: kept on applied,
\* dropped on anything else, after which the source is captured whole.
Acknowledge == /\ reply # 0 /\ job # NoJob /\ reply = job.id
               /\ base' = IF receipts[reply] = "applied" THEN job.whole ELSE None
               /\ acked' = IF receipts[reply] = "applied" THEN job.whole ELSE acked
               /\ baseL' = IF receipts[reply] = "applied" THEN job.wholeL ELSE NoLineage
               /\ job' = NoJob /\ reply' = 0
               /\ UNCHANGED <<native, reads, removed, held, expected, forgotten, applied,
                              jobs, wire, receipts, stable, nativeL, heldL, expectedL>>

\* A lost connection or a stopped process: the sealed job stays queued.
Crash == /\ ~stable /\ (wire # NoJob \/ reply # 0)
         /\ wire' = NoJob /\ reply' = 0
         /\ UNCHANGED <<native, reads, removed, held, expected, forgotten, applied, base,
                        acked, job, jobs, receipts, stable, nativeL, heldL, expectedL, baseL>>

Forget == /\ ~stable /\ ~forgotten /\ forgotten' = TRUE
          /\ held' = <<>> /\ expected' = <<>> /\ heldL' = {} /\ expectedL' = {}
          /\ UNCHANGED <<native, reads, removed, applied, base, acked, job, jobs, wire,
                         reply, receipts, stable, nativeL, baseL>>

\* A complete scan that no longer finds the source removes it: a command of
\* the same client's queue, so between its jobs. Its checkpoint goes; the
\* kept base stays, and no longer holds.
Remove == /\ ~stable /\ ~removed /\ job = NoJob /\ held # <<>>
          /\ removed' = TRUE /\ held' = <<>> /\ expected' = <<>>
          /\ heldL' = {} /\ expectedL' = {} /\ acked' = None
          /\ UNCHANGED <<native, reads, forgotten, applied, base, job, jobs,
                         wire, reply, receipts, stable, nativeL, baseL>>

Stabilize == /\ ~stable /\ stable' = TRUE
             /\ UNCHANGED <<native, reads, removed, held, expected, forgotten, applied,
                            base, acked, job, jobs, wire, reply, receipts,
                            nativeL, heldL, expectedL, baseL>>

Next == Read \/ Capture \/ Send \/ Apply \/ Replay \/ Acknowledge \/ Crash
        \/ Forget \/ Remove \/ Stabilize
Spec == Init /\ [][Next]_vars /\ WF_vars(Capture) /\ WF_vars(Send)
        /\ WF_vars(Apply) /\ WF_vars(Replay) /\ WF_vars(Acknowledge)

TypeOK == /\ native \in Seqs /\ held \in Seqs /\ expected \in Seqs
          /\ forgotten \in BOOLEAN /\ applied \subseteq Seqs
          /\ base \in Seqs \cup {None} /\ acked \in Seqs \cup {None}
          /\ job \in Jobs /\ wire \in Jobs /\ reply \in 0..MaxJobs
          /\ receipts \in [1..MaxJobs -> {"missing", "applied", "rejected"}]
          /\ nativeL \in Lineages /\ heldL \in Lineages /\ expectedL \in Lineages
          /\ baseL \in Lineages \cup {NoLineage}

\* The service holds exactly what sending every source whole would hold.
Equivalent == held = expected /\ heldL = expectedL
TombstoneWins == forgotten => (held = <<>> /\ heldL = {})
\* A kept base was once applied, or is of a forgotten chat, whose commits
\* are all discarded: a lost acknowledgement never becomes one.
BaseWasApplied == base # None => (base \in applied \/ forgotten)
\* Once nothing else happens, the service holds what the agent wrote.
Converges == (stable /\ ~forgotten /\ (native # acked \/ baseL # nativeL))
              ~> (forgotten \/ (held = native /\ heldL = nativeL))
=============================================================================

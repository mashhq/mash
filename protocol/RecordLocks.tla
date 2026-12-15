------------------------------ MODULE RecordLocks ------------------------------
\* One machine's two locks: its machine row, which ingestion, a chat's forget
\* and retirement take, and its record state row, which every record writer
\* and a chat's forget take. A save cites a message of one chat; ingestion
\* rewrites that chat in one long transaction; a forget deletes it and the
\* records citing it.
EXTENDS Naturals
CONSTANTS SaveTakesMachineLock, ForgetTakesRecordLock
VARIABLES machine, record, ingest, save, forget, chat, versions, forgotten,
          seen, evidence
vars == <<machine, record, ingest, save, forget, chat, versions, forgotten,
          seen, evidence>>
Holders == {"none", "ingest", "save", "forget"}

Init == /\ machine = "none" /\ record = "none"
        /\ ingest = "idle" /\ save = "idle" /\ forget = "idle"
        /\ chat = 1 /\ versions = {1} /\ forgotten = FALSE
        /\ seen = 0 /\ evidence = {}

\* `HistoryStore::ingest`: `write_bulk` takes the machine lock with its first
\* statement and keeps it, for minutes for a large source, until commit.
IngestBegin == /\ ingest = "idle" /\ machine = "none"
               /\ machine' = "ingest" /\ ingest' = "writing"
               /\ UNCHANGED <<record, save, forget, chat, versions, forgotten,
                              seen, evidence>>
\* A tombstoned chat is refused; otherwise its new version commits.
IngestCommit == /\ ingest = "writing"
                /\ chat' = IF forgotten THEN chat ELSE chat + 1
                /\ versions' = IF forgotten THEN versions ELSE versions \cup {chat + 1}
                /\ machine' = "none" /\ ingest' = "done"
                /\ UNCHANGED <<record, save, forget, forgotten, seen, evidence>>

\* `mutate_record`: `write_records` takes the record lock (and, before it,
\* the machine lock when SaveTakesMachineLock, as `write` did).
SaveBegin == /\ save = "idle" /\ record = "none"
             /\ (SaveTakesMachineLock => machine = "none")
             /\ record' = "save"
             /\ machine' = IF SaveTakesMachineLock THEN "save" ELSE machine
             /\ save' = "locked"
             /\ UNCHANGED <<ingest, forget, chat, versions, forgotten, seen, evidence>>
Release(holder) ==
    /\ record' = IF record = holder THEN "none" ELSE record
    /\ machine' = IF machine = holder THEN "none" ELSE machine
\* `evidence::verify` reads the committed message: a forgotten chat's is
\* gone and the save is refused, leaving nothing.
SaveVerify == /\ save = "locked"
              /\ IF forgotten
                 THEN /\ save' = "done" /\ Release("save")
                      /\ UNCHANGED seen
                 ELSE /\ seen' = chat /\ save' = "verified"
                      /\ UNCHANGED <<record, machine>>
              /\ UNCHANGED <<ingest, forget, chat, versions, forgotten, evidence>>
SaveCommit == /\ save = "verified"
              /\ evidence' = evidence \cup {seen}
              /\ save' = "done" /\ Release("save")
              /\ UNCHANGED <<ingest, forget, chat, versions, forgotten, seen>>

\* `HistoryStore::forget`: the machine lock, then the record locks, then one
\* commit of the tombstone, the chat's deletion and `mutation::purge`.
ForgetBegin == /\ forget = "idle" /\ machine = "none"
               /\ machine' = "forget" /\ forget' = "machine"
               /\ UNCHANGED <<record, ingest, save, chat, versions, forgotten,
                              seen, evidence>>
ForgetLockRecords == /\ forget = "machine"
                     /\ (ForgetTakesRecordLock => record = "none")
                     /\ record' = IF ForgetTakesRecordLock THEN "forget" ELSE record
                     /\ forget' = "locked"
                     /\ UNCHANGED <<machine, ingest, save, chat, versions,
                                    forgotten, seen, evidence>>
ForgetCommit == /\ forget = "locked"
                /\ forgotten' = TRUE /\ evidence' = {}
                /\ forget' = "done" /\ Release("forget")
                /\ UNCHANGED <<ingest, save, chat, versions, seen>>

Next == IngestBegin \/ IngestCommit \/ SaveBegin \/ SaveVerify \/ SaveCommit
        \/ ForgetBegin \/ ForgetLockRecords \/ ForgetCommit
Spec == Init /\ [][Next]_vars /\ WF_vars(Next)

TypeOK == /\ machine \in Holders /\ record \in Holders
          /\ ingest \in {"idle", "writing", "done"}
          /\ save \in {"idle", "locked", "verified", "done"}
          /\ forget \in {"idle", "machine", "locked", "done"}
          /\ chat \in 1..2 /\ versions \subseteq 1..2
          /\ forgotten \in BOOLEAN /\ seen \in 0..2 /\ evidence \subseteq 1..2
\* A forget leaves no record citing the chat: a save racing it either
\* committed first, and the forget purged it, or found the chat gone.
ForgottenHasNoEvidence == forgotten => evidence = {}
\* Evidence names a version of the chat that was committed.
EvidenceNamesCommittedVersion == evidence \subseteq versions
\* A save waits only for another record writer: never for ingestion.
SavesWaitOnlyForRecordWriters ==
    (save = "idle" /\ record = "none") => ENABLED SaveBegin
\* The lock order (machine before record) leaves no cycle: all three finish.
AllFinish == <>(ingest = "done" /\ save = "done" /\ forget = "done")
=============================================================================

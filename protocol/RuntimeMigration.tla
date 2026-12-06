-------------------------- MODULE RuntimeMigration --------------------------
EXTENDS Naturals, FiniteSets, TLC
CONSTANTS StatementGuard, DrainWriters

OldWriters == {"old-one", "old-two"}
Writers == OldWriters \cup {"current"}
CompiledSchema(writer) == IF writer \in OldWriters THEN 17 ELSE 18
Phases == {"idle", "begun", "table-wait", "row-wait", "admitted",
           "staged", "validated", "failed", "committed", "aborted"}
MigrationPhases == {"idle", "waiting", "locked", "prepared", "done", "aborted"}
ActiveMigration == {"waiting", "locked", "prepared"}

VARIABLES installed, migration, phase, begunSchema, admittedSchema,
          tableHolders, rowOwner, privateChanges, canonical, receipts,
          projection, backfill, commitSchema
vars == <<installed, migration, phase, begunSchema, admittedSchema,
          tableHolders, rowOwner, privateChanges, canonical, receipts,
          projection, backfill, commitSchema>>

Init ==
    /\ installed = 17
    /\ migration = "idle"
    /\ phase = [writer \in Writers |-> "idle"]
    /\ begunSchema = [writer \in Writers |-> 0]
    /\ admittedSchema = [writer \in Writers |-> 0]
    /\ tableHolders = {}
    /\ rowOwner = "none"
    /\ privateChanges = {}
    /\ canonical = {}
    /\ receipts = {}
    /\ projection = {}
    /\ backfill = {}
    /\ commitSchema = [writer \in Writers |-> 0]

\* The two old connections already belong to an older pool. Their build marker
\* never changes when the database advances. An absent old marker is equivalent
\* to 17 for the literal-18 guard. The current pool is exposed after migration.
Begin(writer) ==
    /\ phase[writer] = "idle"
    /\ (writer \in OldWriters \/ installed = 18)
    /\ phase' = [phase EXCEPT ![writer] = "begun"]
    /\ begunSchema' = [begunSchema EXCEPT ![writer] = installed]
    /\ UNCHANGED <<installed, migration, admittedSchema, tableHolders, rowOwner,
                    privateChanges, canonical, receipts, projection, backfill,
                    commitSchema>>

\* BEGIN alone holds no conflicting machine-table lock. A request arriving
\* behind the migration waits. Existing holders can still finish their work.
WaitForTable(writer) ==
    /\ phase[writer] = "begun"
    /\ migration \in ActiveMigration
    /\ phase' = [phase EXCEPT ![writer] = "table-wait"]
    /\ UNCHANGED <<installed, migration, begunSchema, admittedSchema,
                    tableHolders, rowOwner, privateChanges, canonical, receipts,
                    projection, backfill, commitSchema>>

\* SELECT ... FOR UPDATE obtains ROW SHARE on machines before its row lock.
\* Thus a row-lock waiter also prevents the migration's EXCLUSIVE acquisition.
AcquireTable(writer) ==
    /\ phase[writer] \in {"begun", "table-wait"}
    /\ migration \notin ActiveMigration
    /\ tableHolders' = tableHolders \cup {writer}
    /\ phase' = [phase EXCEPT ![writer] = "row-wait"]
    /\ UNCHANGED <<installed, migration, begunSchema, admittedSchema, rowOwner,
                    privateChanges, canonical, receipts, projection, backfill,
                    commitSchema>>

Admit(writer) ==
    /\ phase[writer] = "row-wait"
    /\ rowOwner = "none"
    /\ rowOwner' = writer
    /\ phase' = [phase EXCEPT ![writer] = "admitted"]
    /\ admittedSchema' = [admittedSchema EXCEPT ![writer] = installed]
    /\ UNCHANGED <<installed, migration, begunSchema, tableHolders,
                    privateChanges, canonical, receipts, projection, backfill,
                    commitSchema>>

\* Some commands write other relations before their final guarded machine
\* update. These effects remain transaction-local even if that update fails.
Stage(writer) ==
    /\ phase[writer] = "admitted"
    /\ privateChanges' = privateChanges \cup {writer}
    /\ phase' = [phase EXCEPT ![writer] = "staged"]
    /\ UNCHANGED <<installed, migration, begunSchema, admittedSchema,
                    tableHolders, rowOwner, canonical, receipts, projection,
                    backfill, commitSchema>>

\* BEFORE STATEMENT uses the immutable connection marker and installed trigger.
\* A transaction's earlier BEGIN does not authorize a later guarded statement.
GuardedStatement(writer) ==
    /\ phase[writer] = "staged"
    /\ phase' = [phase EXCEPT ![writer] =
         IF installed = 17 \/ ~StatementGuard \/ CompiledSchema(writer) = 18
         THEN "validated" ELSE "failed"]
    /\ UNCHANGED <<installed, migration, begunSchema, admittedSchema,
                    tableHolders, rowOwner, privateChanges, canonical, receipts,
                    projection, backfill, commitSchema>>

\* PostgreSQL atomic COMMIT is an assumption. History, receipt and any current
\* runtime's projection become durable together, then locks are released.
Commit(writer) ==
    /\ phase[writer] = "validated"
    /\ canonical' = canonical \cup {writer}
    /\ receipts' = receipts \cup {writer}
    /\ projection' = IF installed = 18 /\ CompiledSchema(writer) = 18
                      THEN projection \cup {writer} ELSE projection
    /\ commitSchema' = [commitSchema EXCEPT ![writer] = installed]
    /\ privateChanges' = privateChanges \ {writer}
    /\ tableHolders' = tableHolders \ {writer}
    /\ rowOwner' = "none"
    /\ phase' = [phase EXCEPT ![writer] = "committed"]
    /\ UNCHANGED <<installed, migration, begunSchema, admittedSchema, backfill>>

\* Error, cancellation or connection loss before commit leaves durable state
\* untouched. The failed transaction retains its locks until rollback/close.
Rollback(writer) ==
    /\ phase[writer] \in Phases \ {"idle", "committed", "aborted"}
    /\ privateChanges' = privateChanges \ {writer}
    /\ tableHolders' = tableHolders \ {writer}
    /\ rowOwner' = IF rowOwner = writer THEN "none" ELSE rowOwner
    /\ phase' = [phase EXCEPT ![writer] = "aborted"]
    /\ UNCHANGED <<installed, migration, begunSchema, admittedSchema,
                    canonical, receipts, projection, backfill, commitSchema>>

RequestMigration ==
    /\ migration = "idle"
    /\ migration' = "waiting"
    /\ UNCHANGED <<installed, phase, begunSchema, admittedSchema, tableHolders,
                    rowOwner, privateChanges, canonical, receipts, projection,
                    backfill, commitSchema>>

AcquireMigration ==
    /\ migration = "waiting"
    /\ (~DrainWriters \/ tableHolders = {})
    /\ migration' = "locked"
    /\ UNCHANGED <<installed, phase, begunSchema, admittedSchema, tableHolders,
                    rowOwner, privateChanges, canonical, receipts, projection,
                    backfill, commitSchema>>

PrepareMigration ==
    /\ migration = "locked"
    /\ backfill' = canonical
    /\ migration' = "prepared"
    /\ UNCHANGED <<installed, phase, begunSchema, admittedSchema, tableHolders,
                    rowOwner, privateChanges, canonical, receipts, projection,
                    commitSchema>>

\* Native transactional DDL publishes the ledger, backfill and statement
\* guards together. No app-level journal or separately published schema exists.
CommitMigration ==
    /\ migration = "prepared"
    /\ installed' = 18
    /\ projection' = backfill
    /\ backfill' = {}
    /\ migration' = "done"
    /\ UNCHANGED <<phase, begunSchema, admittedSchema, tableHolders, rowOwner,
                    privateChanges, canonical, receipts, commitSchema>>

RollbackMigration ==
    /\ migration \in ActiveMigration
    /\ migration' = "aborted"
    /\ backfill' = {}
    /\ UNCHANGED <<installed, phase, begunSchema, admittedSchema, tableHolders,
                    rowOwner, privateChanges, canonical, receipts, projection,
                    commitSchema>>

Next == RequestMigration \/ AcquireMigration \/ PrepareMigration \/
        CommitMigration \/ RollbackMigration \/
        (\E writer \in Writers: Begin(writer) \/ WaitForTable(writer) \/
          AcquireTable(writer) \/ Admit(writer) \/ Stage(writer) \/
          GuardedStatement(writer) \/ Commit(writer) \/ Rollback(writer))
Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ installed \in {17, 18}
    /\ migration \in MigrationPhases
    /\ phase \in [Writers -> Phases]
    /\ begunSchema \in [Writers -> {0, 17, 18}]
    /\ admittedSchema \in [Writers -> {0, 17, 18}]
    /\ tableHolders \subseteq Writers
    /\ rowOwner \in Writers \cup {"none"}
    /\ privateChanges \subseteq Writers
    /\ canonical \subseteq Writers
    /\ receipts \subseteq Writers
    /\ projection \subseteq Writers
    /\ backfill \subseteq Writers
    /\ commitSchema \in [Writers -> {0, 17, 18}]

MigrationWaitsForWriters ==
    migration \in {"locked", "prepared"} => tableHolders = {}
RowLockOwnsTableLock == rowOwner # "none" => rowOwner \in tableHolders
NoSupersededCommit ==
    \A writer \in Writers: commitSchema[writer] = 18 => CompiledSchema(writer) = 18
NoSupersededStatement ==
    installed = 18 => \A writer \in OldWriters: phase[writer] # "validated"
AdmittedOldFinishesBeforeMigration ==
    \A writer \in OldWriters:
      (admittedSchema[writer] = 17 /\ phase[writer] \notin {"committed", "aborted"})
      => installed = 17
AtomicWriter ==
    /\ canonical = receipts
    /\ canonical = {writer \in Writers: phase[writer] = "committed"}
    /\ privateChanges \cap canonical = {}
AtomicMigration ==
    /\ (installed = 18) = (migration = "done")
    /\ (installed = 17 => projection = {})
CompleteProjection == installed = 18 => projection = canonical
CurrentWriterAccepted == phase["current"] # "failed"
=============================================================================

-------------------------- MODULE RuntimeMigration --------------------------
EXTENDS Naturals, FiniteSets, TLC
CONSTANTS StatementGuard, DrainWriters, PreviousSchema, CurrentSchema,
          ExistingProjection

OldWriters == {"old-one", "old-two"}
Writers == OldWriters \cup {"current"}
CompiledSchema(writer) ==
    IF writer \in OldWriters THEN PreviousSchema ELSE CurrentSchema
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
    /\ installed = PreviousSchema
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
\* never changes when the database advances. An absent old marker has the same
\* rejection after upgrade. The current pool is exposed after migration.
Begin(writer) ==
    /\ phase[writer] = "idle"
    /\ (writer \in OldWriters \/ installed = CurrentSchema)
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
         IF installed = PreviousSchema \/ ~StatementGuard \/
            CompiledSchema(writer) = CurrentSchema
         THEN "validated" ELSE "failed"]
    /\ UNCHANGED <<installed, migration, begunSchema, admittedSchema,
                    tableHolders, rowOwner, privateChanges, canonical, receipts,
                    projection, backfill, commitSchema>>

\* PostgreSQL atomic COMMIT is an assumption. History, receipt and the writer's
\* applicable projection become durable together, then locks are released.
Commit(writer) ==
    /\ phase[writer] = "validated"
    /\ canonical' = canonical \cup {writer}
    /\ receipts' = receipts \cup {writer}
    /\ projection' = IF ExistingProjection \/
                         (installed = CurrentSchema /\
                          CompiledSchema(writer) = CurrentSchema)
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
    /\ backfill' = IF ExistingProjection THEN {} ELSE canonical
    /\ migration' = "prepared"
    /\ UNCHANGED <<installed, phase, begunSchema, admittedSchema, tableHolders,
                    rowOwner, privateChanges, canonical, receipts, projection,
                    commitSchema>>

\* Native transactional DDL publishes the ledger, view and statement guard
\* together. A view-only migration preserves its already-maintained projection.
CommitMigration ==
    /\ migration = "prepared"
    /\ installed' = CurrentSchema
    /\ projection' = IF ExistingProjection THEN projection ELSE backfill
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
    /\ installed \in {PreviousSchema, CurrentSchema}
    /\ migration \in MigrationPhases
    /\ phase \in [Writers -> Phases]
    /\ begunSchema \in [Writers -> {0, PreviousSchema, CurrentSchema}]
    /\ admittedSchema \in [Writers -> {0, PreviousSchema, CurrentSchema}]
    /\ tableHolders \subseteq Writers
    /\ rowOwner \in Writers \cup {"none"}
    /\ privateChanges \subseteq Writers
    /\ canonical \subseteq Writers
    /\ receipts \subseteq Writers
    /\ projection \subseteq Writers
    /\ backfill \subseteq Writers
    /\ commitSchema \in [Writers -> {0, PreviousSchema, CurrentSchema}]

MigrationWaitsForWriters ==
    migration \in {"locked", "prepared"} => tableHolders = {}
RowLockOwnsTableLock == rowOwner # "none" => rowOwner \in tableHolders
NoSupersededCommit ==
    \A writer \in Writers:
      commitSchema[writer] = CurrentSchema => CompiledSchema(writer) = CurrentSchema
NoSupersededStatement ==
    installed = CurrentSchema =>
      \A writer \in OldWriters: phase[writer] # "validated"
AdmittedOldFinishesBeforeMigration ==
    \A writer \in OldWriters:
      (admittedSchema[writer] = PreviousSchema /\
       phase[writer] \notin {"committed", "aborted"})
      => installed = PreviousSchema
AtomicWriter ==
    /\ canonical = receipts
    /\ canonical = {writer \in Writers: phase[writer] = "committed"}
    /\ privateChanges \cap canonical = {}
AtomicMigration ==
    /\ (installed = CurrentSchema) = (migration = "done")
    /\ (installed = PreviousSchema /\ ~ExistingProjection => projection = {})
CompleteProjection ==
    (ExistingProjection \/ installed = CurrentSchema) => projection = canonical
CurrentWriterAccepted == phase["current"] # "failed"
=============================================================================

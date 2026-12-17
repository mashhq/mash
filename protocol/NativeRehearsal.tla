------------------------- MODULE NativeRehearsal -------------------------
EXTENDS Naturals
CONSTANT DropUnknown, RetryUnknown
VARIABLES phase, receipt, created, acknowledged, dropped, attempts
vars == <<phase, receipt, created, acknowledged, dropped, attempts>>
Init == /\ phase = "new" /\ receipt = FALSE /\ created = FALSE
        /\ acknowledged = FALSE /\ dropped = FALSE /\ attempts = 0
Record == /\ phase = "new" /\ ~receipt
          /\ receipt' = TRUE /\ phase' = "intent"
          /\ UNCHANGED <<created, acknowledged, dropped, attempts>>
Send == /\ phase = "intent" /\ attempts < 2
        /\ attempts' = attempts + 1 /\ phase' = "sent"
        /\ UNCHANGED <<receipt, created, acknowledged, dropped>>
Create == /\ phase = "sent" /\ ~created
          /\ created' = TRUE /\ phase' = "created"
          /\ UNCHANGED <<receipt, acknowledged, dropped, attempts>>
Acknowledge == /\ phase = "created" /\ acknowledged' = TRUE
               /\ phase' = "rehearsing"
               /\ UNCHANGED <<receipt, created, dropped, attempts>>
\* Lost output or a command timeout is not proof CREATE did not commit.
Unknown == /\ phase \in {"intent", "sent", "created"}
           /\ phase' = "unknown"
           /\ UNCHANGED <<receipt, created, acknowledged, dropped, attempts>>
Finish == /\ phase = "rehearsing" /\ phase' = "cleanup"
          /\ UNCHANGED <<receipt, created, acknowledged, dropped, attempts>>
\* A failed restore or migration has the same owned-clone cleanup boundary.
Drop == /\ phase \in {"cleanup", "unknown"}
        /\ (acknowledged \/ DropUnknown)
        /\ dropped' = TRUE /\ created' = FALSE /\ phase' = "cleaned"
        /\ UNCHANGED <<receipt, acknowledged, attempts>>
Retry == /\ RetryUnknown /\ phase = "unknown" /\ attempts < 2
         /\ phase' = "intent"
         /\ UNCHANGED <<receipt, created, acknowledged, dropped, attempts>>
Next == Record \/ Send \/ Create \/ Acknowledge \/ Unknown \/ Finish \/ Drop \/ Retry
Spec == Init /\ [][Next]_vars
TypeOK == /\ phase \in {"new", "intent", "sent", "created", "rehearsing", "cleanup", "unknown", "cleaned"}
          /\ receipt \in BOOLEAN /\ created \in BOOLEAN
          /\ acknowledged \in BOOLEAN /\ dropped \in BOOLEAN /\ attempts \in 0..2
ReceiptBeforeMutation == attempts > 0 => receipt
DropOnlyAcknowledged == dropped => acknowledged
NoBlindRetry == attempts <= 1
=============================================================================

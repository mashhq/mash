# Archive import transaction model

`ArchiveImport` models one admitted machine, three archive requests sharing an
operation identity, and its first ingestion command. Two archive requests have
matching digests. The third has different bytes. The bounded model checks
transactional receipts, replay identity, preservation of admitted ingestion,
and at most one imported history.

## Source mapping

| Model action | Implementation boundary |
| --- | --- |
| `Acquire` | `HistoryStore::write` obtains the machine row lock. |
| `Inspect` | `archive/importing.rs` checks the stored operation receipt and then the untouched-machine predicate within that transaction. |
| Staged phase | The importer reads bounded typed rows into the still-uncommitted transaction and validates the footer and whole-file digest. |
| `Commit` | Canonical rows, the message metadata projection (`mash.message_analytics`), recalculated history head and `archive_imports` receipt commit together. |
| `Upload` | The first ingestion transaction obtains the same machine row lock and advances its ingestion sequence. |
| `Abort` | Malformed input, a failed database operation or dropped transaction rolls back every imported row. |
| `LoseResponse` | A committed response is lost while the durable receipt remains available. |

An upload may follow a successful import. An import after an acknowledged
upload must fail its pristine check. Replaying a committed import remains
permitted after later ingestion and returns the original receipt.

## Deliberate mutations

- `ArchiveImportMissingGuard` admits import after the first upload and violates
  `UploadPreserved`.
- `ArchiveImportSplitReceipt` exposes imported history before its receipt and
  violates `AtomicReceipt`.
- `ArchiveImportChangedDigest` returns a committed receipt for a conflicting
  request and violates `ImmutableOperation`.

The PostgreSQL regressions cover truncated input after canonical inserts,
unchanged state after rollback, exact replay, changed digest rejection,
concurrent identical imports, and import racing the first upload. They also
exercise source contributions, source coverage, retained files, branch identity,
and memory history through actual export/import calls.

The importer finishes each chat with `ChatWrite::finish` (`history/writing/chat.rs`) on its transaction connection
to derive turns, tool activity and the analytical metadata projection. Migration
18's projection adds writes inside the existing `Commit` boundary. The model's
actions and atomicity assumptions remain unchanged. Import regressions compare
the projection with canonical metadata after success and after rollback.

The importer also refreshes planner statistics inside its transaction, first
after 1,000 messages and then at doubling counts, for the tables its per-chat
statements read: messages, message payloads, turns and tool activity. These
refreshes change plans only. They add no durable write, and they roll back or
commit with the staged phase, so the model's actions are unchanged. Each takes
a table lock that conflicts with another `ANALYZE` of the same table until the
import ends, which the one-machine model does not cover: a second machine's
large import waits at its own refresh.

The CLI also holds the local upload-queue writer lock while importing and
requires that queue to be unused. `cli_archive_roundtrip_preserves_history_and_replays_import_receipt`
exercises upload, authenticated export, corrupt-body rejection, successful
import, identical receipt replay, search and view through the normal commands.
HTTP mutation admission remains owned by the worker after a client disconnects.
Uploads and downloads have bounded disk spools and a 30-minute deadline.

## Bounds and assumptions

The model has one machine and four requests. PostgreSQL row locking and atomic
commit are assumptions backed by disposable database tests. File framing,
checksums, foreign keys, content masking, authorization and storage durability
are outside this model. Abort represents transaction rollback, including
connection cancellation. It does not simulate power loss. Qdrant replay occurs
after the canonical transaction and follows the existing view certification
guards. The model establishes bounded safety and makes no liveness claim.

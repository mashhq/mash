# Native reflection file compatibility

This concrete store reads the original format-2 writeup/facts envelopes and
format-1 paid-score envelope, using the existing shared Context, Writeup and
Pushback types. `RecordRef` is a private stored leaf: no shared equivalent exists.
It reuses the actual period key and existing platform durability/file-lock code.
The original Python implementation and tests are unchanged.

`oracles.py` calls original service/store functions on supplied synthetic history.
Only the clock is fixed. It captures three genuine stored files, fourteen scope
and period keys, their raw score-file digest, delete and forget outcomes. Rust
tests compare all keys and the exact original/trimmed score-file bytes and
digests; typed writeup/facts round trips use the actual shared models. Tests also
cover all three independent quotas, size caps, legacy optional fields, unchanged
scores after prose deletion/record forget, scope isolation, private file modes,
symlink rejection and unlinking, interrupted Python/Rust temporary-file cleanup,
and cancellation/deadline/decoded-allocation refusals.

The group reports directory is supplied by the authenticated caller. `Store::open`
adds `reflections`; it never derives authority from nodes, scope, fingerprints,
uploaded history or writer labels. Store methods are synchronous filesystem work
for the admitted blocking worker. All operations use the existing private lock,
with a ten-second maximum and cooperative Work checks. Locks cover individual
operations, as in the original; no atomic multi-request score merge is promised.

The caller must reserve actual already-live borrowed saved-record/request/Scope
capacities, then pass the remaining Work budget for storage workspace. Reads
admit bounded file bytes and the existing conservative lexical record allocation
bound before typed decoding. Writes bound the encoded buffer before growth.
Forget additionally reserves its actual retained path list while reading files.
This does not establish aggregate caller admission, authenticated canonical reads,
facts freshness, Mashy-only writes, score joins/settling or deployment root/data
migration: those remain separate service integration obligations.

Concrete `retained_bytes(&Work)` methods on Scope, Store, SavedReflection,
SavedFacts, SavedScores, StaleWriteup and KeptScores include each value's inline
header and all actual owned capacities. They reuse the existing Context and
Writeup counters and subtract those headers when the shared model is embedded.
Store excludes a returned file result and lock; the caller adds simultaneously
live values once. Tests cover unused path/string/vector capacities and exact
budget versus one-byte-short boundaries.

The common `decode_writeup(raw, work, Mode)` codec restores original missing kind,
version and provisional count defaults on the shared Writeup. Only Incoming mode
normalizes negative provisional counts, which canonical counting replaces;
Stored mode rejects them. Numeric literal 2.0 is accepted as version 2, matching
the measured Pydantic Literal rule. Other stored envelope version fields retain
the integer boundary used by released Rust clients/files. Leaf shape functions
enforce original model constraints; canonical citations and application text/count
rules remain the existing checks module's responsibility.

The enclosing reflection module remains behind its existing test gate. A focused
store commit does not activate a production persistence path or retire Python.
No protocol-model change is needed: this slice preserves the original sequential
file-operation ordering and advisory-lock boundary and reuses existing durable
primitives; it adds no publication, retry or acknowledgement protocol.

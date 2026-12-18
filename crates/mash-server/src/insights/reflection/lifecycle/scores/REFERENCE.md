# Paid-score lifecycle reference

This slice implements the domain transitions in the original
`reflection/service.py`: `join`, `kept_scores`, `keep` and `settled`. It calls
the existing concrete store and genuine candidate/standing functions. It does
not authenticate a request, read canonical history, call a decision service,
judge a writeup or activate a production caller.

`kept` finishes incoming score persistence before it returns and takes no
history argument. Without incoming scores it only reads: stale scores, input
hashes and raw file bytes remain unchanged. Only `InvalidReflection` may be
replaced when new scores arrive. Storage I/O, lock, quota and Work failures
propagate. A storage-free call returns owned incoming scores without a digest.

The caller invokes `settle_incoming` only after incoming scores were kept and
the canonical selection was verified. It uses actual candidates and standing
scores, retaining the old raw digest/file when the score sequence is unchanged.
Legacy missing input hashes acquire the genuine candidate hash only during
settling. Same-scorer joins retain earlier other prompts first and every new
score last; source-qualified identities, duplicate ordering, metadata from the
incoming batch, skipped batches, token totals and the 12000-score cap follow the
original. Token totals beyond the shared Rust u64 boundary fail explicitly.

Each operation admits its real borrowed Store, selectors, timestamp and scores
with output/lookups/envelopes before allocation; storage gets the remaining
workspace after those live values are reserved. Settling reuses Found's actual
History/Core ancestor counter. Held's counter includes its inline header and
all actual owned capacities. The caller must separately reserve unrelated
simultaneously live request data before supplying Work. Individual store locks
retain the original boundary; this does not add atomic read/join/write locking.

`oracles.py` calls original functions on synthetic data, fixing only the clock.
Source hashes remain in `goldens.json`. Seven complete joins, a compact exact
ordered-byte digest for the real 12000 boundary, five complete keep/read/settle
files/digests, and an actual late rejected writeup are captured. Rust compares
these outcomes and independently verifies that a later canonical cancellation
also leaves paid bytes intact. The original Python test files are unchanged.

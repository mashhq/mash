# Question execution

`QuestionExecution` checks four bounded jobs: two independent steps, one that
reads the first, and a final reduce that reads the second and third. Two jobs
may run together. Each holds two abstract tokens before sending; a successful
reply charges one or two. The budget is five, with one token reserved for the
reduce during earlier admissions.

`Start` maps to the dependency check and bounded admission in
`app/core/questions/execution.rs`, and to the estimate reservation in
`app/core/questions/purse/reservation.rs`. The estimate mutex is acquired
before reading settled Meter usage, and held until the new likely reservation
is recorded. `Finish` separates the awaited request from settlement and
reservation release: the Meter settles first, then the likely hold drops.
The implementation briefly counts both during that interval; treating them
as one atomic replacement is conservative for admission. Cloned Run contexts
share the meters and estimate state rather than copying budgets.

`Fail` prevents new jobs while admitted siblings finish. The shared admission
gate in `app/core/questions/run/admission.rs` bounds requests across steps and
nested batches, checks the stop before and after waiting, and keeps each
permit through the admitted exchange and its one possible correction.
`extract.rs` and `search/chapters.rs` use bounded streams of nested work.
They drain admitted exchanges after an error, so their Meters settle before
the owning step returns. Candidate order is restored after completion;
the shared gate, rather than a separate budget for each stream, bounds
model requests across all nested and top-level work. This uses the same
modeled admission/settlement transitions and does not change the TLA actions.
The model charges
the whole reservation for an ambiguous failed response. Rust may have no
reported charge for that response, and must not interpret that as a free
retry. `Cancel` abstracts stopping admissions, not durable recovery. A dropped
question is never resumed automatically. `Skip` includes an unavailable input
and a refused budget. The model checks no retries, completed inputs, bounded
concurrency and reserved plus spent usage within the ceiling.

The model uses a common upper bound for cost. Rust separately reserves worst
case on `mash-llm`'s Meter and likely use against a calibrated estimate; actual
use may exceed the likely estimate and stop later work. The modeled ceiling
is the worst-case bound, not a claim that calibrated predictions are exact.
It omits lookup contents, phase allocation, pricing, citation validation,
duplicate-method caching and UI events. It establishes bounded safety only,
not network liveness or a proof of the Rust implementation. Nested model
requests must obey the same reservations; focused Rust tests cover the
concrete holds and failure paths.

Reading selection and phase allocation are deliberately outside this model.
`search/selection.rs` prices an unresolved extraction from its possible input
chats; execution requires its completed selection. Only a resolved pool is
reused. Fixed chat reads share one ceiling with extraction and reduction,
because they perform no relevance tests; searches retain their three phase
shares. Rust tests check selection failures, narrowing and overlapping chapter
retrieval; the TLA ceiling does not establish those content properties.

Question progress is a bounded latest-state watch channel, shared by Run
forks. Each snapshot replaces the previous one, including its answer parts:
a slow reader cannot lose a reset while retaining an earlier draft. The
optional `answer_with_progress` path streams the reduce through the same
Meter and single-correction exchange. `citing/streaming.rs` parses complete
parts from a bounded JSON prefix and runs the normal citation and numeric
checks before publishing them. An invalid prefix, correction or failed
request clears the parts. The complete response remains authoritative and
must pass the full draft check. These properties are tested in Rust, outside
the TLA model; the model does not certify streaming content or UI behavior.

`QuestionExecutionNoHolds` deliberately omits outstanding reservations from
admission and must violate `WithinBudget`. `QuestionExecutionNoInputs` starts
a dependent job before its inputs finish and must violate `InputsFinished`.
Both run with the positive model through `just protocol-check`.

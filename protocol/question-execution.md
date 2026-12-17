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
Chapter retrieval runs first, preserving candidate order. The selected
dialogue is then packed across chapter boundaries, at most four chapters and
24,000 dialogue characters per batch. Short chapters share one extraction;
independent batches run up to four at once under the same model gate. Each
item retains its source/chat identity and its citation handle. Admission
counts the serialized extraction input, including those source labels. A
refused batch counts none of its chapters as read; empty chapters need no
model request. Search version 4 binds approval to this changed reading recipe.
Each chapter retains eight claims and 1,500 reply tokens of allowance: a
four-chapter batch can return 32 claims within 6,000 reply tokens. The request
schema, response validation, likely reservation and maximum Meter check use
that batch's allowance. Ordinary extraction still allows eight claims. Only
the source lines a returned claim cites accompany the claims in the step
result, so a cross-chat claim resolves to every cited message. The reduce
is shown the claims and counts, not those retained source lines. This
preserves output headroom, not proof of equivalent extraction quality; fewer
calls still require a quality comparison on real questions.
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

Before unapproved extraction or reading, `early.rs` can compose from
complete cheap-step results. It requires the model to identify every planned
need as satisfied, no missing evidence, and valid citations and numbers.
This is a model sufficiency judgment, not a proof of semantic completeness.
Incomplete drafts are discarded without publishing their parts. Complete
drafts replace the final composition and mark the remaining steps skipped.
The attempt shares the model gate and Meter, is included in the estimate,
and retains only one final composition reservation. An empty reading pool
does not replace that spent Meter. Approved reading requests and caller-mode
requests skip the attempt. Rust tests check these transitions; the TLA model
does not model the sufficiency decision or the content of evidence.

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

MCP `ask_history` opts into snapshots when its call carries a progress token.
The request-local sink passes through the ordinary typed operation facade;
notifications use that token and increasing sequence numbers, with the
snapshot in `_meta["io.getmash/question-progress"]`. They are not indexing
events. A notification timeout stops notifications, not the admitted tool
call; the final tool result remains authoritative. Caller-mode questions
return evidence for the calling agent to write from, so their progress shows
steps and estimates, without claiming to stream that agent's later prose.

The report's `/api/insights/documents/question/stream` POST uses the same
answer handler as its JSON route, behind the same origin and consent checks.
SSE events are `progress` replacement snapshots, then `done` with the complete
answer and report revision, or `failed`, which clears provisional content.
The response owns the work and drops it on disconnect; it never retries a
request. Keeping the plan still happens only after a successful answer and
against the revision read before execution.

Mashy scopes the same sink around its `ask` lookup and sends
`question_progress` events on its existing SSE response. The lookup's normal
result still goes back to the outer conversation. Its later text is the final
reply; question parts are provisional and must be cleared on a failed event
or replaced when the outer reply arrives. Other lookups do not create a
question sink, and neither path approves reading chats automatically.

The browser validates the progress fields it renders, and treats each snapshot
as a replacement. Its bounded SSE reader owns cancellation and rejects EOF
without a terminal event. Mashy's provisional parts are held separately from
conversation turns, cleared on correction, stop or failure, and replaced by
the outer model's text; they are never sent back as a previous assistant turn.
Browser tests hold the stream open while checking those transitions.

`QuestionExecutionNoHolds` deliberately omits outstanding reservations from
admission and must violate `WithinBudget`. `QuestionExecutionNoInputs` starts
a dependent job before its inputs finish and must violate `InputsFinished`.
Both run with the positive model through `just protocol-check`.

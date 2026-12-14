"""Read a period's reflection, or validate and keep a writeup for it."""

from __future__ import annotations

import hashlib
from datetime import UTC, datetime
from functools import cache
from pathlib import Path

from ..errors import AnalyticsError
from ..models import ChatRef
from ..reports.reflections import (
    ReflectionStore,
    SavedFacts,
    SavedReflection,
    SavedScores,
    StaleWriteup,
)
from . import context, history, sections, writeup
from .friction import named, standing
from .memory import MemoryRows, RecordRef
from .models import ReflectionContext
from .writeup_models import (
    MAX_SCORED_PROMPTS,
    CandidatePrompt,
    Pushback,
    ReflectionFactsRequest,
    ReflectionPromptsRequest,
    ReflectionPromptsResult,
    ReflectionRequest,
    ReflectionResult,
    StaleReason,
)

PACKAGE = Path(__file__).resolve().parents[1]


@cache
def facts_code() -> str:
    """This runtime's code: facts kept by other code are measured again.

    Every module of the package counts, not only the reflection's, so a change
    anywhere the facts might depend on retires them.
    """
    digest = hashlib.sha256()
    for path in sorted(PACKAGE.rglob("*.py")):
        digest.update(path.relative_to(PACKAGE).as_posix().encode() + b"\0")
        digest.update(hashlib.sha256(path.read_bytes()).digest())
    return digest.hexdigest()


def execute(request: ReflectionRequest, reports_dir: Path | None) -> ReflectionResult:
    """Facts always; the saved writeup with its state when storage is configured.

    A writeup whose period gained or changed history, or whose memory rows
    changed, is returned marked stale. One whose period lost a chat, a cited
    message or a memory record it was written with is deleted and not served.
    Mash writes every reflection itself: one saved by anything else, as agents
    once could, reads as none and cannot be saved. Saving
    validates the writeup against the history sent with the request and
    replaces the period's previous writeup.

    With the history's fingerprint, the facts are kept under it with the
    writeup's state, so ``cached`` can answer while the history is unchanged.
    Scores a decision service gave are kept for the period on their own
    (``reports/reflections.py``) before anything else, and every later read of
    the period, saving its writeup included, counts friction from them: a read
    that replaces the facts copy cannot lose them.
    """
    nodes = sorted(request.nodes) if request.nodes is not None else None
    store = (
        ReflectionStore(reports_dir, request.scope) if reports_dir is not None else None
    )
    scores, scores_digest = kept_scores(store, nodes, request)
    period_history = history.read(
        request.dataset,
        request.period,
        exclude_subagents=request.scope.exclude_subagents if request.scope else True,
    )
    if store is not None and scores is not None and request.pushback is not None:
        scores, scores_digest = settled(
            store, nodes, request, (scores, scores_digest), period_history
        )
    facts = context.build(period_history, request.interruptions, scores, request.memory)
    if store is None:
        if request.writeup is not None:
            raise AnalyticsError(
                "reports_unavailable", "Saved report storage is not configured."
            )
        return ReflectionResult(context=facts, writeup=None, writeup_state="none")
    result = judged(request, store, nodes, facts, period_history)
    if request.fingerprint is not None:
        store.save_facts(
            SavedFacts(
                nodes=nodes,
                period=request.period,
                fingerprint=request.fingerprint,
                code=facts_code(),
                saved_at=now(),
                context=facts,
                stale_writeup=stale_writeup(result),
                scores=scores_digest,
            )
        )
    return result


def kept_scores(
    store: ReflectionStore | None,
    nodes: list[str] | None,
    request: ReflectionRequest,
) -> tuple[Pushback | None, str | None]:
    """The scores to count friction from, and the digest of their kept copy.

    Scores sent with the request join the period's kept scores by the same
    scorer and are kept first, so a failure later in the read loses nothing
    that was paid for; without them, the period's kept scores count.
    """
    if store is None:
        return request.pushback, None
    if request.pushback is None:
        kept = store.scores(nodes, request.period)
        if kept is None:
            return None, None
        return kept.pushback, kept.digest
    try:
        earlier = store.scores(nodes, request.period)
    except AnalyticsError:
        # A damaged copy is replaced by the scores that just arrived.
        earlier = None
    joined = join(None if earlier is None else earlier.pushback, request.pushback)
    return joined, keep(store, nodes, request, joined)


def join(earlier: Pushback | None, new: Pushback) -> Pushback:
    """``new`` with the scores ``earlier`` holds by the same scorer for other prompts.

    A period skipped for its size keeps its earlier scores for a later
    writing with a larger bound.
    """
    if earlier is None or earlier.scorer != new.scorer:
        return new
    judged = {named(score.ref) for score in new.scores}
    room = MAX_SCORED_PROMPTS - len(new.scores)
    others = [score for score in earlier.scores if named(score.ref) not in judged][
        :room
    ]
    return new.model_copy(
        update={
            "scores": [*others, *new.scores],
            "input_tokens": earlier.input_tokens + new.input_tokens,
        }
    )


def keep(
    store: ReflectionStore,
    nodes: list[str] | None,
    request: ReflectionRequest,
    pushback: Pushback,
) -> str:
    saved = SavedScores(
        nodes=nodes, period=request.period, saved_at=now(), pushback=pushback
    )
    return store.save_scores(saved)


def settled(
    store: ReflectionStore,
    nodes: list[str] | None,
    request: ReflectionRequest,
    kept: tuple[Pushback, str | None],
    period_history: history.PeriodHistory,
) -> tuple[Pushback, str | None]:
    """The scores that stand for the period as read, kept in place of ``scores``.

    Scores for prompts that left the period or read differently now are
    dropped here, when the period is written, and never by a plain read.
    """
    scores, digest = kept
    left = standing(context.scorable(period_history), scores)
    if left == scores.scores:
        return scores, digest
    settled_scores = scores.model_copy(update={"scores": left})
    return settled_scores, keep(store, nodes, request, settled_scores)


def now() -> str:
    return datetime.now(UTC).isoformat(timespec="seconds")


def prompts(
    request: ReflectionPromptsRequest, reports_dir: Path | None = None
) -> ReflectionPromptsResult:
    """The period's candidate prompts still to judge; none over the limit.

    A candidate whose kept score by the request's scorer still stands is not
    named again, so writing a period a second time sends only what is new or
    reads differently. The limit bounds the period's candidates, not the ones
    still to judge. Nothing is changed here: scores that no longer stand are
    dropped when the new ones are kept (``settled``).
    """
    found = context.scorable(
        history.read(
            request.dataset,
            request.period,
            exclude_subagents=request.scope.exclude_subagents
            if request.scope
            else True,
        )
    )
    kept = None
    if reports_dir is not None and request.scorer is not None:
        nodes = sorted(request.nodes) if request.nodes is not None else None
        try:
            kept = ReflectionStore(reports_dir, request.scope).scores(
                nodes, request.period
            )
        except AnalyticsError:
            # A damaged copy holds nothing to reuse; new scores replace it.
            kept = None
    held = 0 if kept is None else len(kept.pushback.scores)
    judged: set[tuple[str, str, str]] = set()
    if kept is not None and kept.pushback.scorer == request.scorer:
        judged = {named(score.ref) for score in standing(found, kept.pushback)}
    dropped = held - len(judged)
    if len(found) > request.limit:
        return ReflectionPromptsResult(
            prompts=len(found), candidates=[], reused=len(judged), dropped=dropped
        )
    return ReflectionPromptsResult(
        prompts=len(found),
        candidates=[
            CandidatePrompt(
                ref=candidate.ref,
                agent_said=candidate.agent_said,
                person_wrote=candidate.person_wrote,
                input=candidate.input,
            )
            for candidate in found
            if named(candidate.ref) not in judged
        ],
        reused=len(judged),
        dropped=dropped,
    )


def cached(
    request: ReflectionFactsRequest, reports_dir: Path | None
) -> ReflectionResult | None:
    """The kept facts and writeup if the period's history is still as measured.

    Nothing when no facts are kept for this fingerprint and this code, or when
    the saved writeup was not judged against them, or when they were not
    measured with the period's kept scores: the period is then read again. A
    writeup is current only if it was found current for this very
    fingerprint; one found stale is served stale with the shares measured
    then. Forgetting history changes the fingerprint, so a writeup that lost
    history is always judged, and deleted, by a fresh read.
    """
    if reports_dir is None:
        return None
    store = ReflectionStore(reports_dir, request.scope)
    nodes = sorted(request.nodes) if request.nodes is not None else None
    kept = store.facts(nodes, request.period)
    if (
        kept is None
        or kept.fingerprint != request.fingerprint
        or kept.code != facts_code()
        # Measured before the period's scores were kept, or with others.
        or kept.scores != store.scores_digest(nodes, request.period)
    ):
        return None
    facts = kept.context.model_copy(update={"period": request.period})
    saved = store.get(nodes, request.period)
    if saved is None or saved.writeup.generated_by.via != "mashy":
        return ReflectionResult(context=facts, writeup=None, writeup_state="none")
    if saved.month_fingerprint == request.fingerprint:
        return ReflectionResult(
            context=facts,
            writeup=saved.writeup,
            writeup_state="current",
            saved_at=saved.saved_at,
        )
    stale = kept.stale_writeup
    if stale is None or stale.saved_at != saved.saved_at:
        return None
    return ReflectionResult(
        context=facts,
        writeup=stale.writeup,
        writeup_state="stale",
        stale_reason=stale.stale_reason,
        saved_at=saved.saved_at,
    )


def stale_writeup(result: ReflectionResult) -> StaleWriteup | None:
    if result.writeup is None or result.stale_reason is None or result.saved_at is None:
        return None
    return StaleWriteup(
        saved_at=result.saved_at,
        stale_reason=result.stale_reason,
        writeup=result.writeup,
    )


def judged(
    request: ReflectionRequest,
    store: ReflectionStore,
    nodes: list[str] | None,
    facts: ReflectionContext,
    period_history: history.PeriodHistory,
) -> ReflectionResult:
    memory = request.memory
    if request.writeup is not None:
        if request.writeup.generated_by.via != "mashy":
            raise AnalyticsError(
                "invalid_writeup",
                "generated_by: Mash writes reflections itself; another writer's"
                " cannot be saved.",
            )
        writeup.validate(request.writeup, request.period, period_history, facts)
        saved = SavedReflection(
            nodes=nodes,
            period=request.period,
            history_fingerprint=facts.history_fingerprint,
            source_revision=facts.source_revision,
            saved_at=now(),
            chats=[
                ChatRef(source_id=source_id, chat_id=chat_id)
                for source_id, chat_id in period_history.chats
            ],
            writeup=writeup.with_shares(
                sections.with_counts(request.writeup, facts), period_history
            ),
            month_fingerprint=request.fingerprint,
            records=[] if memory is None else record_refs(memory),
            memory_fingerprint=None if memory is None else memory.fingerprint(),
        )
        store.save(saved)
        return served(facts, saved, period_history)
    saved = store.get(nodes, request.period)
    if saved is None:
        return ReflectionResult(context=facts, writeup=None, writeup_state="none")
    if saved.writeup.generated_by.via != "mashy":
        return ReflectionResult(context=facts, writeup=None, writeup_state="none")
    if removed(saved, period_history) or forgotten(saved, memory):
        # Forgotten history invalidates the writeup outright: its prose may
        # still paraphrase what was forgotten, so nothing of it is kept.
        store.delete(nodes, request.period)
        return ReflectionResult(context=facts, writeup=None, writeup_state="none")
    if saved.history_fingerprint != facts.history_fingerprint:
        return served(facts, saved, period_history, "history_changed")
    if (
        memory is not None
        and saved.memory_fingerprint is not None
        and saved.memory_fingerprint != memory.fingerprint()
    ):
        # The month's memory changed: a record saved, revised, replaced or
        # withdrawn in it. The one reason covers it; an earlier Mash knows
        # no other.
        return served(facts, saved, period_history, "history_changed")
    adopted = memory is not None and saved.memory_fingerprint is None
    if adopted or (
        request.fingerprint is not None
        and saved.month_fingerprint != request.fingerprint
    ):
        # The period's dialogue and memory decide; a writeup they find
        # current is marked current for this fingerprint too. One saved before
        # fingerprints existed is marked the first time its period is read,
        # and one saved before memory was read takes the memory it is first
        # read with.
        update: dict[str, object] = {
            "writeup": writeup.with_shares(saved.writeup, period_history)
        }
        if request.fingerprint is not None:
            update["month_fingerprint"] = request.fingerprint
        if memory is not None and adopted:
            update["records"] = record_refs(memory)
            update["memory_fingerprint"] = memory.fingerprint()
        saved = saved.model_copy(update=update)
        store.save(saved)
    return served(facts, saved, period_history)


def record_refs(memory: MemoryRows) -> list[RecordRef]:
    return [
        RecordRef(source_id=source_id, record_id=record_id)
        for source_id, record_id in sorted(memory.names())
    ]


def forgotten(saved: SavedReflection, memory: MemoryRows | None) -> bool:
    """Whether a record the writeup was written with is gone from the period.

    The period's rows hold every record saved, replaced or withdrawn in it,
    whatever became of it since, so one missing was forgotten. Unknown when
    the service sent no rows.
    """
    if memory is None:
        return False
    held = {(ref.source_id, ref.record_id) for ref in saved.records}
    return not held <= memory.names()


def removed(saved: SavedReflection, period_history: history.PeriodHistory) -> bool:
    """Whether a chat the period held when saved, or a cited message, is gone."""
    chats = {(ref.source_id, ref.chat_id) for ref in saved.chats}
    return not chats <= period_history.chats.keys() or not writeup.still_cited(
        saved.writeup, period_history
    )


def served(
    facts: ReflectionContext,
    saved: SavedReflection,
    period_history: history.PeriodHistory,
    stale_reason: StaleReason | None = None,
) -> ReflectionResult:
    """The writeup with shares of the current history; a stale one is still shown."""
    return ReflectionResult(
        context=facts,
        writeup=writeup.with_shares(saved.writeup, period_history),
        writeup_state="current" if stale_reason is None else "stale",
        stale_reason=stale_reason,
        saved_at=saved.saved_at,
    )

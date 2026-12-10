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
    StaleWriteup,
)
from . import context, history, sections, writeup
from .models import Period, ReflectionContext
from .writeup_models import (
    CandidatePrompt,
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

    A writeup whose period gained or changed history is returned marked stale.
    One whose period lost a chat or a cited message is deleted and not served.
    Mash writes every reflection itself: one saved by anything else, as agents
    once could, reads as none and cannot be saved. Saving
    validates the writeup against the history sent with the request and
    replaces the period's previous writeup.

    With the history's fingerprint, the facts are kept under it with the
    writeup's state, so ``cached`` can answer while the history is unchanged.
    Friction scored for that same history is kept with them: a request
    without scores, such as saving the writeup they were written for, keeps
    it rather than dropping it.
    """
    period_history = history.read(request.dataset, request.period)
    facts = context.build(period_history, request.interruptions, request.pushback)
    nodes = sorted(request.nodes) if request.nodes is not None else None
    if reports_dir is not None and request.pushback is None:
        facts = kept_friction(
            ReflectionStore(reports_dir),
            nodes,
            request.period,
            request.fingerprint,
            facts,
        )
    if reports_dir is None:
        if request.writeup is not None:
            raise AnalyticsError(
                "reports_unavailable", "Saved report storage is not configured."
            )
        return ReflectionResult(context=facts, writeup=None, writeup_state="none")
    store = ReflectionStore(reports_dir)
    result = judged(request, store, nodes, facts, period_history)
    if request.fingerprint is not None:
        store.save_facts(
            SavedFacts(
                nodes=nodes,
                period=request.period,
                fingerprint=request.fingerprint,
                code=facts_code(),
                saved_at=datetime.now(UTC).isoformat(timespec="seconds"),
                context=facts,
                stale_writeup=stale_writeup(result),
            )
        )
    return result


def prompts(request: ReflectionPromptsRequest) -> ReflectionPromptsResult:
    """The period's candidate prompts, or none when there are more than the limit."""
    found = context.scorable(history.read(request.dataset, request.period))
    if len(found) > request.limit:
        return ReflectionPromptsResult(prompts=len(found), candidates=[])
    return ReflectionPromptsResult(
        prompts=len(found),
        candidates=[
            CandidatePrompt(
                ref=candidate.ref,
                agent_said=candidate.agent_said,
                person_wrote=candidate.person_wrote,
            )
            for candidate in found
        ],
    )


def kept_friction(
    store: ReflectionStore,
    nodes: list[str] | None,
    period: Period,
    fingerprint: str | None,
    facts: ReflectionContext,
) -> ReflectionContext:
    """``facts`` with the friction kept for the same history by the same code."""
    if fingerprint is None:
        return facts
    kept = store.facts(nodes, period)
    if (
        kept is None
        or kept.fingerprint != fingerprint
        or kept.code != facts_code()
        or kept.context.history_fingerprint != facts.history_fingerprint
        or kept.context.friction_unmeasured == "not_scored"
    ):
        return facts
    old = kept.context
    by_chat = {
        (chat.ref.source_id, chat.ref.chat_id): chat.pushback for chat in old.chats
    }
    by_project = {project.name: project.pushback for project in old.projects}
    return facts.model_copy(
        update={
            "friction": old.friction,
            "friction_unmeasured": old.friction_unmeasured,
            "chats": [
                chat.model_copy(
                    update={
                        "pushback": by_chat.get((chat.ref.source_id, chat.ref.chat_id))
                    }
                )
                for chat in facts.chats
            ],
            "projects": [
                project.model_copy(update={"pushback": by_project.get(project.name)})
                for project in facts.projects
            ],
        }
    )


def cached(
    request: ReflectionFactsRequest, reports_dir: Path | None
) -> ReflectionResult | None:
    """The kept facts and writeup if the period's history is still as measured.

    Nothing when no facts are kept for this fingerprint and this code, or when
    the saved writeup was not judged against them: the period is then read
    again. A writeup is current only if it was found current for this very
    fingerprint; one found stale is served stale with the shares measured
    then. Forgetting history changes the fingerprint, so a writeup that lost
    history is always judged, and deleted, by a fresh read.
    """
    if reports_dir is None:
        return None
    store = ReflectionStore(reports_dir)
    nodes = sorted(request.nodes) if request.nodes is not None else None
    kept = store.facts(nodes, request.period)
    if (
        kept is None
        or kept.fingerprint != request.fingerprint
        or kept.code != facts_code()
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
            saved_at=datetime.now(UTC).isoformat(timespec="seconds"),
            chats=[
                ChatRef(source_id=source_id, chat_id=chat_id)
                for source_id, chat_id in period_history.chats
            ],
            writeup=writeup.with_shares(
                sections.with_counts(request.writeup, facts), period_history
            ),
            month_fingerprint=request.fingerprint,
        )
        store.save(saved)
        return served(facts, saved, period_history)
    saved = store.get(nodes, request.period)
    if saved is None:
        return ReflectionResult(context=facts, writeup=None, writeup_state="none")
    if saved.writeup.generated_by.via != "mashy":
        return ReflectionResult(context=facts, writeup=None, writeup_state="none")
    if removed(saved, period_history):
        # Forgotten history invalidates the writeup outright: its prose may
        # still paraphrase what was forgotten, so nothing of it is kept.
        store.delete(nodes, request.period)
        return ReflectionResult(context=facts, writeup=None, writeup_state="none")
    if saved.history_fingerprint != facts.history_fingerprint:
        return served(facts, saved, period_history, "history_changed")
    if (
        request.fingerprint is not None
        and saved.month_fingerprint != request.fingerprint
    ):
        # The period's dialogue decides, as it always has; a writeup it finds
        # current is marked current for this fingerprint too. One saved before
        # fingerprints existed is marked the first time its period is read.
        saved = saved.model_copy(
            update={
                "month_fingerprint": request.fingerprint,
                "writeup": writeup.with_shares(saved.writeup, period_history),
            }
        )
        store.save(saved)
    return served(facts, saved, period_history)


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

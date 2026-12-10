"""Read a period's reflection, or validate and keep a writeup for it."""

from __future__ import annotations

from datetime import UTC, datetime
from pathlib import Path

from ..errors import AnalyticsError
from ..models import ChatRef
from ..reports.reflections import ReflectionStore, SavedReflection
from . import context, history, writeup
from .models import (
    ReflectionContext,
    ReflectionRequest,
    ReflectionResult,
    StaleReason,
)


def execute(request: ReflectionRequest, reports_dir: Path | None) -> ReflectionResult:
    """Facts always; the saved writeup with its state when storage is configured.

    A writeup whose period gained or changed history is returned marked stale.
    One whose period lost a chat or a cited message is deleted and not served.
    Mash writes every reflection itself: one saved by anything else, as agents
    once could, reads as none and cannot be saved. Saving
    validates the writeup against the history sent with the request and
    replaces the period's previous writeup.
    """
    period_history = history.read(request.dataset, request.period)
    facts = context.build(period_history, request.interruptions)
    nodes = sorted(request.nodes) if request.nodes is not None else None
    if reports_dir is None:
        if request.writeup is not None:
            raise AnalyticsError(
                "reports_unavailable", "Saved report storage is not configured."
            )
        return ReflectionResult(context=facts, writeup=None, writeup_state="none")
    store = ReflectionStore(reports_dir)
    if request.writeup is not None:
        if request.writeup.generated_by.via != "mashy":
            raise AnalyticsError(
                "invalid_writeup",
                "generated_by: Mash writes reflections itself; another writer's"
                " cannot be saved.",
            )
        writeup.validate(
            request.writeup,
            request.period,
            period_history,
            [(chat.ref.source_id, chat.ref.chat_id) for chat in facts.chats],
        )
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
            writeup=writeup.with_shares(request.writeup, period_history),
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

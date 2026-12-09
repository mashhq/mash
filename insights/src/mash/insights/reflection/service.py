"""Read a period's reflection, or validate and keep a writeup for it."""

from __future__ import annotations

from datetime import UTC, datetime
from pathlib import Path

from ..errors import AnalyticsError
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

    A stale writeup is still returned, marked stale with its reason; one whose
    cited history was forgotten loses those citations, also on disk. Saving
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
        writeup.validate(request.writeup, request.period, period_history)
        saved = SavedReflection(
            nodes=nodes,
            period=request.period,
            history_fingerprint=facts.history_fingerprint,
            source_revision=facts.source_revision,
            saved_at=datetime.now(UTC).isoformat(timespec="seconds"),
            writeup=writeup.with_shares(request.writeup, period_history),
        )
        store.save(saved)
        return served(facts, saved, period_history)
    saved = store.get(nodes, request.period)
    if saved is None:
        return ReflectionResult(context=facts, writeup=None, writeup_state="none")
    if not writeup.still_cited(saved.writeup, period_history):
        # Forgotten words leave the stored copy now; the rest is shown as stale.
        saved = saved.model_copy(
            update={"writeup": writeup.without_forgotten(saved.writeup, period_history)}
        )
        store.save(saved)
        return served(facts, saved, period_history, "cited_history_removed")
    if saved.history_fingerprint != facts.history_fingerprint:
        return served(facts, saved, period_history, "history_changed")
    return served(facts, saved, period_history)


def served(
    facts: ReflectionContext,
    saved: SavedReflection,
    period_history: history.PeriodHistory,
    stale_reason: StaleReason | None = None,
) -> ReflectionResult:
    """The writeup with shares of the current history; stale ones are still shown."""
    return ReflectionResult(
        context=facts,
        writeup=writeup.with_shares(saved.writeup, period_history),
        writeup_state="current" if stale_reason is None else "stale",
        stale_reason=stale_reason,
        saved_at=saved.saved_at,
    )

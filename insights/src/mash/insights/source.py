"""Bounded invocation of the canonical Rust snapshot reader."""

from __future__ import annotations

import threading
import time
from pathlib import Path
from typing import TYPE_CHECKING

import orjson
from pydantic import ValidationError

from .errors import AnalyticsError
from .models import ReadPlan, Snapshot, SnapshotScope
from .selection import canonical_scope

if TYPE_CHECKING:
    from .analysis.models import AnalysisOptions

MAX_SOURCE_BYTES = 256 * 1024 * 1024


def read_snapshot(
    executable: str,
    config: str | Path | None,
    *,
    database: str | Path | None = None,
    shared: bool = False,
    analysis: AnalysisOptions | None = None,
    scope: SnapshotScope | None = None,
    plan: ReadPlan | None = None,
    deadline: float | None = None,
    cancel_event: threading.Event | None = None,
) -> Snapshot:
    from .analysis.runtime import invoke

    if sum(value is not None for value in (analysis, scope, plan)) > 1:
        raise AnalyticsError("invalid_selection", "Choose one snapshot selection.")
    command = [executable]
    if config is not None:
        command.extend(["--config", str(config)])
    if database is not None:
        command.extend(["--db", str(database)])
    mode, payload = "--analytics-source", b""
    if scope is not None:
        mode, payload = "--analytics-scope", scope.model_dump_json().encode()
    if plan is not None:
        mode, payload = "--analytics-plan", plan.model_dump_json().encode()
    if analysis is not None:
        selection = canonical_scope(analysis.selection).model_dump(mode="json")
        selection.pop("exclude_subagents")
        mode = "--analytics-selection"
        payload = orjson.dumps({**selection, "text": analysis.text})
    if len(payload) > 60 * 1024:
        raise AnalyticsError(
            "selection_too_large",
            "The selection exceeds 60 KiB. "
            "Select fewer references or use project and date filters.",
        )
    command.extend(["query", mode])
    if shared:
        command.append("--shared")
    try:
        raw = invoke(
            command,
            payload,
            deadline=deadline if deadline is not None else time.monotonic() + 120,
            cancel_event=cancel_event,
            maximum=MAX_SOURCE_BYTES,
        )
    except AnalyticsError as error:
        # Preserve source error names and any specific error from the Rust reader.
        failures = {
            "analysis_unavailable": ("source_unavailable", "Could not run Mash."),
            "analysis_worker": ("source_unavailable", "The snapshot reader failed."),
            "analysis_timeout": ("source_timeout", "Reading silver timed out."),
            "result_too_large": (
                "source_too_large",
                "Snapshot exceeds its byte limit.",
            ),
        }
        if analysis is None and error.code in failures:
            code, message = failures[error.code]
            raise AnalyticsError(code, message) from error
        raise
    try:
        snapshot = Snapshot.model_validate_json(raw)
    except ValidationError as error:
        raise AnalyticsError(
            "invalid_snapshot", "Mash returned an incompatible snapshot."
        ) from error
    expected_scope = plan.selection if plan is not None else scope
    if (plan is not None or scope is not None) and snapshot.scope != expected_scope:
        raise AnalyticsError(
            "invalid_snapshot", "Mash returned a snapshot with a different scope."
        )
    if plan is not None and snapshot.available_tables() != frozenset(plan.tables):
        raise AnalyticsError(
            "invalid_snapshot", "Mash returned a different loaded-table manifest."
        )
    return snapshot

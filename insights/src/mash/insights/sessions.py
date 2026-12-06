"""Activity-session detail rows compiled by the shared analytical builder."""

from __future__ import annotations

import threading
from typing import TYPE_CHECKING

from .errors import AnalyticsError
from .models import Limits
from .result import QueryResult

if TYPE_CHECKING:
    from .sdk import Session


def activity_sessions(
    session: Session,
    *,
    idle_minutes: float,
    limits: Limits | None,
    cancel_event: threading.Event | None,
) -> QueryResult:
    result = (
        session.query("sessions")
        .session(idle_minutes=idle_minutes)
        .select(
            "source_id",
            "chat_id",
            "session_number",
            "started_at",
            "ended_at",
            "elapsed_minutes",
            "message_count",
            "agent",
            "project",
            "machine",
        )
        .order_by("source_id", "chat_id", "session_number")
        .run(limits=limits, cancel_event=cancel_event)
    )
    # Unbounded history can include undated rows which sessionization excludes.
    # The revision check prevents attaching newer coverage to older session rows.
    missing = session.sql(
        "SELECT count(*) AS missing FROM messages WHERE created_at IS NULL",
        cancel_event=cancel_event,
    )
    if missing.provenance.source_revision != result.provenance.source_revision:
        raise AnalyticsError(
            "source_changed", "History changed while computing session coverage."
        )
    unknown = missing.rows[0][0]
    result.warnings.append(
        "Session durations span recorded events in the selected history; "
        "single-event sessions have zero duration."
    )
    if unknown:
        result.warnings.append(f"Excluded {unknown} messages with unknown times.")
    return result

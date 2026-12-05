"""Deterministic activity sessions derived from canonical event timestamps."""

from typing import Annotated

from pydantic import Field, TypeAdapter

from .models import Scalar

IDLE_MINUTES = TypeAdapter(Annotated[float, Field(gt=0, allow_inf_nan=False)])


def session_query(idle_minutes: float) -> tuple[str, dict[str, Scalar]]:
    idle = IDLE_MINUTES.validate_python(idle_minutes, strict=True)
    return (
        """
        WITH ordered AS (
            SELECT source_id, chat_id, id, ordinal, created_at,
                lag(created_at) OVER (
                    PARTITION BY source_id, chat_id
                    ORDER BY created_at, ordinal, id
                ) AS previous_at
            FROM messages
            WHERE created_at IS NOT NULL
        ), boundaries AS (
            SELECT *, CASE WHEN previous_at IS NULL
                OR date_diff('millisecond', previous_at, created_at)
                    / 60000.0 > $idle_minutes
                THEN 1 ELSE 0 END AS starts_session
            FROM ordered
        ), numbered AS (
            SELECT *, sum(starts_session) OVER (
                PARTITION BY source_id, chat_id
                ORDER BY created_at, ordinal, id ROWS UNBOUNDED PRECEDING
            ) AS session_number
            FROM boundaries
        ), sessions AS (
            SELECT source_id, chat_id, session_number,
                min(created_at) AS started_at,
                max(created_at) AS ended_at,
                date_diff('millisecond', min(created_at), max(created_at))
                    / 60000.0 AS elapsed_minutes,
                count(*) AS message_count
            FROM numbered
            GROUP BY source_id, chat_id, session_number
        )
        SELECT s.*, c.agent, c.project, n.node AS machine
        FROM sessions s
        JOIN chats c ON c.source_id = s.source_id AND c.id = s.chat_id
        JOIN sources n ON n.id = s.source_id
        ORDER BY s.source_id, s.chat_id, s.session_number
    """,
        {"idle_minutes": idle},
    )

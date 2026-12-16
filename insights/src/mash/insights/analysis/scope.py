"""Intersect session and operation selections before requesting canonical records."""

from datetime import UTC, datetime

from ..models import QueryScope
from .models import AnalysisScope


def intersect(base: QueryScope | None, selected: AnalysisScope) -> AnalysisScope:
    if base is None:
        return selected.model_copy(deep=True)
    values = selected.model_dump()
    for field in ("sources", "agents", "exporters", "projects", "topics", "subjects"):
        outer, inner = getattr(base, field), getattr(selected, field)
        if outer is not None:
            values[field] = tuple(
                item for item in outer if inner is None or item in inner
            )
    for field, choose in (("start", max), ("end", min)):
        timestamp = getattr(base, field)
        if timestamp is not None:
            outer = datetime.fromtimestamp(timestamp / 1000, UTC)
            inner = getattr(selected, field)
            values[field] = choose(outer, inner) if inner is not None else outer
    chats = selected.chats
    if base.chats is not None:
        chats = tuple(item for item in base.chats if chats is None or item in chats)
    turns = selected.turns
    if base.turns is not None:
        turns = tuple(item for item in base.turns if turns is None or item in turns)
    if turns is not None and chats is not None:
        allowed = {(item.source_id, item.chat_id) for item in chats}
        turns = tuple(
            item for item in turns if (item.source_id, item.chat_id) in allowed
        )
        chats = None
    values.update(
        chats=chats,
        turns=turns,
        exclude_subagents=base.exclude_subagents or selected.exclude_subagents,
    )
    if (
        values["start"] is not None
        and values["end"] is not None
        and values["start"] >= values["end"]
    ):
        values.update(chats=(), turns=None, start=None, end=None)
    return AnalysisScope.model_validate(values)

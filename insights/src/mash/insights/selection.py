"""The SDK and canonical reader select the same source-qualified records."""

from __future__ import annotations

import hashlib
from typing import TYPE_CHECKING

from .errors import AnalyticsError
from .models import ALL_TABLES, Snapshot, SnapshotScope
from .snapshot import validate_identity
from .tool_rows import select_tools

if TYPE_CHECKING:
    from .analysis.models import AnalysisScope


def canonical_scope(
    scope: AnalysisScope, *, exclude_subagents: bool = False
) -> SnapshotScope:
    values = scope.model_dump(mode="json")
    values["start"] = int(scope.start.timestamp() * 1000) if scope.start else None
    values["end"] = int(scope.end.timestamp() * 1000) if scope.end else None
    values["exclude_subagents"] = exclude_subagents
    return SnapshotScope.model_validate(values)


def select_snapshot(snapshot: Snapshot, scope: SnapshotScope) -> Snapshot:
    """Filter an explicit snapshot, preserving original chat and turn bounds.

    A previously scoped snapshot cannot establish coverage for a different scope.
    Use SQL/analysis filters within it, or select again from the original source.
    """
    validate_identity(snapshot)
    if snapshot.scope is not None or snapshot.available_tables() != ALL_TABLES:
        if snapshot.scope != scope:
            raise AnalyticsError(
                "scope_mismatch",
                "This snapshot already has a scope. Select from the original "
                "source to change it, or filter its records in your query.",
            )
        return snapshot.model_copy(deep=True)
    chat_refs = (
        {(ref.source_id, ref.chat_id) for ref in scope.chats}
        if scope.chats is not None
        else None
    )
    turn_refs = (
        {(ref.source_id, ref.chat_id, ref.turn_id) for ref in scope.turns}
        if scope.turns is not None
        else None
    )
    eligible_chats = {
        (chat.source_id, chat.id)
        for chat in snapshot.chats
        if (chat_refs is None or (chat.source_id, chat.id) in chat_refs)
        and (scope.sources is None or chat.source_id in scope.sources)
        and (scope.agents is None or chat.agent in scope.agents)
        and (scope.projects is None or chat.project in scope.projects)
        and not (scope.exclude_subagents and chat.is_subagent)
    }
    messages = []
    unknown_dates = 0
    dated = scope.start is not None or scope.end is not None
    for message in snapshot.messages:
        if (message.source_id, message.chat_id) not in eligible_chats:
            continue
        if (
            turn_refs is not None
            and (message.source_id, message.chat_id, message.turn_id) not in turn_refs
        ):
            continue
        timestamp = message.created_at
        if dated and timestamp is None:
            unknown_dates += 1
            continue
        if timestamp is not None and (
            (scope.start is not None and timestamp < scope.start)
            or (scope.end is not None and timestamp >= scope.end)
        ):
            continue
        messages.append(message)
    chat_ids = {(m.source_id, m.chat_id) for m in messages}
    turn_ids = {(m.source_id, m.turn_id) for m in messages if m.turn_id is not None}
    message_ids = {(m.source_id, m.id) for m in messages}
    evidence = [
        e for e in snapshot.evidence if (e.source_id, e.message_id) in message_ids
    ]
    memory_ids = {(e.source_id, e.record_id) for e in evidence}
    digest = hashlib.sha256(
        snapshot.snapshot_id.encode() + b"\0" + scope.model_dump_json().encode()
    ).hexdigest()
    return snapshot.model_copy(
        update={
            "snapshot_id": f"scope-{digest}",
            "scope": scope.model_copy(deep=True),
            "excluded_undated_messages": unknown_dates,
            "messages": messages,
            "tool_calls": select_tools(snapshot.tool_calls, messages),
            "chats": [c for c in snapshot.chats if (c.source_id, c.id) in chat_ids],
            "turns": [t for t in snapshot.turns if (t.source_id, t.id) in turn_ids],
            "evidence": evidence,
            "memories": [
                m for m in snapshot.memories if (m.source_id, m.id) in memory_ids
            ],
        },
    ).model_copy(deep=True)

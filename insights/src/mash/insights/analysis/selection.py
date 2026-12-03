"""Resolve every analytical selection against one validated silver snapshot."""

import hashlib

import orjson

from ..errors import AnalyticsError
from ..models import Message, Snapshot
from ..snapshot import validate_identity
from .models import (
    AnalysisCoverage,
    AnalysisOptions,
    PreparedAnalysis,
    PreparedUnit,
    UnitRef,
)


def prepare(snapshot: Snapshot, options: AnalysisOptions) -> PreparedAnalysis:
    validate_identity(snapshot)
    scope = options.selection
    chats = {(chat.source_id, chat.id): chat for chat in snapshot.chats}
    turns = {(turn.source_id, turn.chat_id, turn.id) for turn in snapshot.turns}
    selected_chats = (
        {(ref.source_id, ref.chat_id) for ref in scope.chats}
        if scope.chats is not None
        else set(chats)
    )
    selected_turns = (
        {(ref.source_id, ref.chat_id, ref.turn_id) for ref in scope.turns}
        if scope.turns is not None
        else turns
    )
    if not selected_chats <= chats.keys() or not selected_turns <= turns:
        raise AnalyticsError(
            "unknown_selection", "A selected chat or turn is unavailable."
        )
    if scope.sources is not None and not set(scope.sources) <= {
        source.id for source in snapshot.sources
    }:
        raise AnalyticsError("unknown_selection", "A selected source is unavailable.")
    chosen_chats = {
        key: chat
        for key, chat in chats.items()
        if key in selected_chats
        and (scope.sources is None or chat.source_id in scope.sources)
        and (scope.projects is None or chat.project in scope.projects)
        and (scope.agents is None or chat.agent in scope.agents)
    }
    identities = (
        [(source, chat, None) for source, chat in chosen_chats]
        if options.unit == "chat"
        else [key for key in selected_turns if key[:2] in chosen_chats]
    )
    messages: dict[tuple[str, str, str | None], list[Message]] = {
        key: [] for key in identities
    }
    start = scope.start.timestamp() * 1000 if scope.start else None
    end = scope.end.timestamp() * 1000 if scope.end else None
    dated = start is not None or end is not None
    unknown_time = 0
    date_matched: set[tuple[str, str, str | None]] = set()
    for message in snapshot.messages:
        key = (
            message.source_id,
            message.chat_id,
            message.turn_id if options.unit == "turn" else None,
        )
        if key not in messages or message.role not in {"user", "assistant"}:
            continue
        if options.text == "user" and message.role != "user":
            continue
        if message.dialogue_text is not None:
            if not message.dialogue_text:
                continue
            message = message.model_copy(update={"content": message.dialogue_text})
        if dated:
            if message.created_at is None:
                unknown_time += 1
                continue
            if start is not None and message.created_at < start:
                continue
            if end is not None and message.created_at >= end:
                continue
        date_matched.add(key)
        messages[key].append(message)
    if dated:
        messages = {
            key: items for key, items in messages.items() if key in date_matched
        }
    eligible = {
        key: items
        for key, items in messages.items()
        if any(message.content.strip() for message in items)
    }
    keys = sorted(eligible, key=lambda key: orjson.dumps(key))
    if options.sample_size is not None and len(keys) > options.sample_size:
        keys = sorted(
            keys,
            key=lambda key: hashlib.sha256(orjson.dumps([options.seed, key])).digest(),
        )[: options.sample_size]
        keys.sort(key=lambda key: orjson.dumps(key))
    if len(keys) > options.limits.max_units:
        raise AnalyticsError(
            "analysis_budget",
            f"Selection has {len(keys)} units; "
            "narrow it or explicitly choose sample_size.",
        )
    units = []
    total_bytes = 0
    for source, chat, turn in keys:
        selected = sorted(
            eligible[(source, chat, turn)], key=lambda message: message.ordinal
        )
        content = "\n".join(message.content for message in selected)
        total_bytes += len(content.encode())
        if total_bytes > options.limits.max_text_bytes:
            raise AnalyticsError(
                "analysis_budget",
                f"Selected text exceeds "
                f"{options.limits.max_text_bytes} bytes; narrow or sample.",
            )
        ref = UnitRef(source_id=source, chat_id=chat, turn_id=turn)
        fingerprint = hashlib.sha256(
            orjson.dumps([ref.model_dump(), content])
        ).hexdigest()
        units.append(
            PreparedUnit(
                ref=ref,
                title=chats[(source, chat)].title or chat,
                content=content,
                fingerprint=fingerprint,
                first_message_id=selected[0].id,
                timestamps=sorted(
                    {
                        message.created_at // 86_400_000 * 86_400_000
                        for message in selected
                        if message.created_at is not None
                    }
                ),
            )
        )
    coverage = AnalysisCoverage(
        selected_units=len(messages),
        empty_units=len(messages) - len(eligible),
        eligible_units=len(eligible),
        sampled_out_units=len(eligible) - len(keys),
        attempted_units=len(keys),
        unknown_time_messages=unknown_time,
        selected_messages=sum(len(items) for items in messages.values()),
        text_bytes=total_bytes,
        sampled=len(keys) < len(eligible),
    )
    return PreparedAnalysis(
        snapshot_id=snapshot.snapshot_id,
        unit=options.unit,
        text=options.text,
        coverage=coverage,
        sources=snapshot.sources,
        units=units,
    )

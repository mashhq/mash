"""Resolve every analytical selection against one validated history dataset."""

import hashlib
from zoneinfo import ZoneInfo

import orjson

from ..dataset import validate_identity
from ..errors import AnalyticsError
from ..models import Chat, Dataset, Message
from . import acknowledgements
from .cleaning import Identity, clean
from .days import day_floor_ms
from .models import (
    AnalysisCoverage,
    AnalysisOptions,
    Guidance,
    PreparedAnalysis,
    PreparedUnit,
    UnitRef,
)


def prepare(dataset: Dataset, options: AnalysisOptions) -> PreparedAnalysis:
    validate_identity(dataset)
    scope = options.selection
    chats = {(chat.source_id, chat.id): chat for chat in dataset.chats}
    turns = {(turn.source_id, turn.chat_id, turn.id) for turn in dataset.turns}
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
        source.id for source in dataset.sources
    }:
        raise AnalyticsError("unknown_selection", "A selected source is unavailable.")
    chosen_chats = {
        key: chat
        for key, chat in chats.items()
        if key in selected_chats
        and (scope.sources is None or chat.source_id in scope.sources)
        and (scope.projects is None or chat.project in scope.projects)
        and (scope.agents is None or chat.agent in scope.agents)
        and (scope.exporters is None or chat.exporter in scope.exporters)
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
    for message in dataset.messages:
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
    selected_count = len(messages)
    subagent_excluded = 0
    if scope.exclude_subagents or options.controls.exclude_subagents:
        filtered = {
            key: items
            for key, items in messages.items()
            if not chats[key[:2]].is_subagent
        }
        subagent_excluded = len(messages) - len(filtered)
        messages = filtered
    eligible = {
        key: items
        for key, items in messages.items()
        if any(message.content.strip() for message in items)
    }
    empty_count = len(messages) - len(eligible)
    originals = eligible
    acknowledgement_messages = 0
    acknowledgement_excluded = []
    if options.controls.acknowledgement_mode == "exclude":
        eligible, acknowledgement_messages = acknowledgements.exclude(eligible)
        acknowledgement_excluded = [
            prepared_unit(key, originals[key], "", chats[key[:2]], [], options.zone)
            for key, items in eligible.items()
            if not any(message.content.strip() for message in items)
        ]
        eligible = {
            key: items
            for key, items in eligible.items()
            if any(message.content.strip() for message in items)
        }
    message_contents = {
        key: [
            message.content
            for message in sorted(items, key=lambda message: message.ordinal)
        ]
        for key, items in eligible.items()
    }
    contents, changes = clean(message_contents, options.controls)
    changes.acknowledgement_messages = acknowledgement_messages
    context_refs: dict[Identity, list[UnitRef]] = {}
    if options.controls.acknowledgement_mode == "context":
        contents, context_refs = acknowledgements.contextualize(
            contents, eligible, changes
        )
    changes.affected_units = sum(
        contents.get(key, "")
        != "\n".join(
            m.content for m in sorted(items, key=lambda message: message.ordinal)
        )
        for key, items in originals.items()
    )
    cleaned_empty = sum(not content.strip() for content in contents.values())
    eligible = {key: items for key, items in eligible.items() if contents[key].strip()}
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
        content = contents[(source, chat, turn)]
        total_bytes += len(content.encode())
        if total_bytes > options.limits.max_text_bytes:
            raise AnalyticsError(
                "analysis_budget",
                f"Selected text exceeds "
                f"{options.limits.max_text_bytes} bytes; narrow or sample.",
            )
        units.append(
            prepared_unit(
                (source, chat, turn),
                selected,
                content,
                chats[(source, chat)],
                context_refs.get((source, chat, turn), []),
                options.zone,
            )
        )
    coverage = AnalysisCoverage(
        selected_units=selected_count,
        empty_units=empty_count,
        eligible_units=len(eligible),
        sampled_out_units=len(eligible) - len(keys),
        attempted_units=len(keys),
        unknown_time_messages=unknown_time,
        selected_messages=sum(len(items) for items in messages.values()),
        text_bytes=total_bytes,
        sampled=len(keys) < len(eligible),
        subagent_excluded_units=subagent_excluded,
        cleaned_empty_units=cleaned_empty,
        acknowledgement_excluded_units=len(acknowledgement_excluded),
    )
    return PreparedAnalysis(
        source_revision=dataset.source_revision,
        scope=dataset.scope,
        excluded_undated_messages=dataset.excluded_undated_messages,
        excluded_automated_messages=dataset.excluded_automated_messages,
        unit=options.unit,
        text=options.text,
        coverage=coverage,
        sources=dataset.sources,
        warnings=list(dataset.warnings),
        units=units,
        preparation_changes=changes,
        guidance=guidance(options),
        acknowledgement_excluded=sorted(
            acknowledgement_excluded,
            key=lambda unit: orjson.dumps(unit.ref.model_dump()),
        ),
    )


def prepared_unit(
    key: Identity,
    messages: list[Message],
    content: str,
    chat: Chat,
    context_refs: list[UnitRef],
    zone: ZoneInfo,
) -> PreparedUnit:
    ref = UnitRef(source_id=key[0], chat_id=key[1], turn_id=key[2])
    selected = sorted(messages, key=lambda message: message.ordinal)
    # Context identity participates even when two turns have identical text.
    payload = [ref.model_dump(), content]
    if context_refs:
        payload.append([reference.model_dump() for reference in context_refs])
    return PreparedUnit(
        ref=ref,
        title=chat.title or chat.id,
        content=content,
        fingerprint=hashlib.sha256(orjson.dumps(payload)).hexdigest(),
        first_message_id=selected[0].id,
        project=chat.project,
        # Each day the unit has dialogue on, as the day's first instant in the
        # analysis's zone: theme support counts these days.
        timestamps=sorted(
            {
                day_floor_ms(message.created_at, zone)
                for message in selected
                if message.created_at is not None
            }
        ),
        context_refs=context_refs,
    )


def guidance(options: AnalysisOptions) -> list[Guidance]:
    texts: list[tuple[str, str]] = []
    if options.controls.focus is not None:
        texts.append(("focus", options.controls.focus.description))
    for category in options.controls.categories:
        texts.append((f"category:{category.id}:description", category.description))
        texts.extend(
            (f"category:{category.id}:example:{index}", text)
            for index, text in enumerate(category.examples)
        )
    return [
        Guidance(
            key=key,
            content=content,
            fingerprint="guidance:"
            + hashlib.sha256(orjson.dumps([key, content])).hexdigest(),
        )
        for key, content in texts
    ]

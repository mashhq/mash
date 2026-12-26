"""The canonical parity record (harness spec §4).

One JSON record per (connector, store), produced identically from the Rust
reader's and the Python connector's wire output. Field-by-field diff; no
fuzzy matching. The only normalisations are the spec's: the staging root's
absolute path is replaced by ``<stage>`` wherever it appears, and
path-derived message IDs are mapped to positional ``#n`` — here and inside
``context.id`` — exactly as ``snapshot.rs`` does, because some providers'
identities are derived from the store's location.
"""

from __future__ import annotations

from typing import Any

from .driver import ReaderRun

type Record = dict[str, Any]


def _strip(value: Any, stage_prefix: str) -> Any:
    if isinstance(value, str):
        return value.replace(stage_prefix, "<stage>")
    if isinstance(value, list):
        return [_strip(item, stage_prefix) for item in value]
    if isinstance(value, dict):
        return {key: _strip(item, stage_prefix) for key, item in value.items()}
    return value


def _effective_dialogue(row: dict) -> str:
    dialogue = row.get("dialogue_text")
    if dialogue is None:
        content = row.get("content")
        return content if isinstance(content, str) else ""
    return dialogue if isinstance(dialogue, str) else ""


def _message_record(row: dict, positions: dict[str, str]) -> Record:
    context = row.get("context") or {}
    context_id = context.get("id")
    tools = row.get("tools") or {}
    calls = [
        {
            "call_id": call.get("call_id"),
            "name": call.get("name"),
            "input": call.get("input"),
        }
        for call in tools.get("tool_calls") or []
    ]
    results = [
        {
            "call_id": result.get("call_id"),
            "is_error": result.get("is_error"),
        }
        for result in tools.get("tool_results") or []
    ]
    model = tools.get("model") or {}
    return {
        "id": positions.get(str(row.get("id")), row.get("id")),
        "context": {
            "kind": context.get("kind"),
            "id": positions.get(str(context_id), context_id)
            if context_id is not None
            else None,
        },
        "role": row.get("role"),
        "content": row.get("content"),
        "dialogue_text": row.get("dialogue_text"),
        "created_at": row.get("created_at"),
        "tool_calls": calls,
        "tool_results": results,
        "model_observed": model.get("observed"),
        "model_requested": model.get("requested"),
    }


def _chat_record(chat: dict, rows: list[dict]) -> Record:
    positions = {str(row.get("id")): f"#{index}" for index, row in enumerate(rows)}
    messages = [_message_record(row, positions) for row in rows]
    roles: dict[str, int] = {}
    dialogue_characters = 0
    dialogue_messages = 0
    tool_calls = 0
    tool_results = 0
    tool_errors = 0
    models: set[str] = set()
    for row, message in zip(rows, messages, strict=True):
        role = str(row.get("role"))
        roles[role] = roles.get(role, 0) + 1
        dialogue = _effective_dialogue(row)
        if dialogue:
            dialogue_messages += 1
            dialogue_characters += len(dialogue)
        tool_calls += len(message["tool_calls"])
        tool_results += len(message["tool_results"])
        tool_errors += sum(
            1 for result in message["tool_results"] if result["is_error"]
        )
        for key in ("model_observed", "model_requested"):
            if message[key]:
                models.add(str(message[key]))
    return {
        "id": chat.get("id"),
        "project": chat.get("project"),
        "repository": chat.get("repository"),
        "title": chat.get("title"),
        "created_at": chat.get("created_at"),
        "updated_at": chat.get("updated_at"),
        "origin": chat.get("origin"),
        "enrichment": chat.get("enrichment"),
        "lineage": chat.get("lineage"),
        "counts": {
            "n_messages": len(messages),
            "n_dialogue": dialogue_messages,
            "dialogue_characters": dialogue_characters,
            "roles": dict(sorted(roles.items())),
            "n_tool_calls": tool_calls,
            "n_tool_results": tool_results,
            "n_tool_errors": tool_errors,
            "models": sorted(models),
        },
        "messages": messages,
    }


def build_record(
    connector: str,
    store: str,
    run: ReaderRun,
    stage_prefix: str,
) -> Record:
    """Canonicalise one reader run over one staged store."""

    sources = sorted(
        (
            {
                "key": source.get("key"),
                "revision": source.get("revision"),
                "size_bytes": source.get("size_bytes"),
            }
            for source in run.scan.sources
        ),
        key=lambda source: str(source["key"]),
    )
    chats = []
    reads = []
    for read in run.reads:
        reads.append(
            {
                "source_key": read.source_key,
                "outcome": read.outcome,
                "failure": read.failure,
                "malformed_records": read.malformed_records,
                "first_record_issue": read.first_record_issue,
            }
        )
        if read.chat is not None:
            chats.append(_chat_record(read.chat, read.rows))
    chats.sort(key=lambda chat: str(chat["id"]))
    reads.sort(key=lambda item: str(item["source_key"]))
    record: Record = {
        "connector": connector,
        "store": store,
        "scan": {
            "complete": run.scan.complete,
            "failure": run.scan.failure,
            "sources": sources,
        },
        "reads": reads,
        "chats": chats,
        "transport_error": run.transport_error,
    }
    return _strip(record, stage_prefix)

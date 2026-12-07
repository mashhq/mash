"""Frozen legacy canonical chat/message projections, preserving native IDs."""

import sqlite3
from typing import Any, TypedDict

import orjson

from .codec import silver_text


class ChatFrame(TypedDict):
    type: str
    chat: dict[str, Any]
    ssh_copy: bool
    source_session: str | None


class MessageFrame(TypedDict):
    type: str
    message: dict[str, Any]


def context(parent: str | None) -> dict[str, str]:
    if parent is None:
        return {"kind": "linear"}
    if parent == "":
        return {"kind": "root"}
    return {"kind": "parent", "id": parent}


def chat_frame(database: sqlite3.Connection, row: sqlite3.Row) -> ChatFrame:
    fields = ("id", "provider", "title", "project", "repository", "created_at", "updated_at")
    chat = {key: row[key] for key in fields}
    evidence = database.execute(
        "SELECT evidence FROM chat_enrichment WHERE chat_id=?", (row["id"],)
    ).fetchone()
    chat["enrichment"] = orjson.loads(evidence[0]) if evidence else None
    marker = database.execute(
        "SELECT * FROM chat_subagents WHERE chat_id=?", (row["id"],)
    ).fetchone()
    chat["subagent"] = None
    if marker:
        chat["subagent"] = {key: marker[key] for key in marker.keys() if key != "chat_id"}
        if marker["finished"] is not None:
            chat["subagent"]["finished"] = bool(marker["finished"])
    ssh = database.execute("SELECT 1 FROM chat_ssh_copies WHERE chat_id=?", (row["id"],)).fetchone()
    return {
        "type": "chat",
        "chat": chat,
        "ssh_copy": bool(ssh),
        "source_session": row["source_session"],
    }


def message_frame(row: sqlite3.Row) -> MessageFrame:
    content = silver_text(row["content_packed"])
    projection = row["search_projection"]
    return {
        "type": "message",
        "message": {
            "id": row["id"],
            "chat_id": row["chat_id"],
            "ordinal": row["ordinal"],
            "role": row["role"],
            "context": context(row["context_parent"]),
            "content": content,
            "projection": content if projection is None else projection,
            "created_at": row["created_at"],
            "tools": orjson.loads(row["metadata"]) if row["metadata"] else {},
            "attachments": orjson.loads(row["attachments"]),
            "generation": None,
            "vector": None,
        },
    }


def source_metadata(database: sqlite3.Connection, chat: sqlite3.Row) -> dict[str, object]:
    frame = chat_frame(database, chat)
    metadata = dict(frame["chat"])
    metadata.pop("provider")
    metadata["ssh_copy"] = frame["ssh_copy"]
    metadata["source_session"] = frame["source_session"]
    return metadata


def unknown_evidence(metadata: dict[str, object]) -> dict[str, object]:
    def origin(field: str) -> dict[str, str] | None:
        return {"kind": "unknown"} if metadata[field] is not None else None

    return {
        "version": 1,
        "title": origin("title"),
        "project": origin("project"),
        "repository": origin("repository"),
        "timestamps": {"created_at": origin("created_at"), "updated_at": origin("updated_at")},
    }

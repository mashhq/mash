"""Retain recorded contribution identities without guessing absent provider files."""

import sqlite3

import blake3
import orjson

from .codec import Writer, silver_text
from .history import context, message_frame, source_metadata, unknown_evidence

CHECKPOINTS = "SELECT * FROM source_checkpoints ORDER BY provider,source_key"


def source_identity(provider: str, key: str) -> dict[str, str]:
    return {"provider": provider, "key": blake3.blake3(key.encode()).hexdigest()}


def lookup(
    database: sqlite3.Connection, checkpoint: sqlite3.Row
) -> tuple[sqlite3.Row | None, sqlite3.Row | None]:
    provider, key = checkpoint["provider"], checkpoint["source_key"]
    contribution = (
        database.execute("SELECT * FROM claude_sources WHERE source_key=?", (key,)).fetchone()
        if provider == "claude-code"
        else None
    )
    if contribution:
        chat = database.execute(
            "SELECT * FROM chats WHERE id=?", (contribution["chat_id"],)
        ).fetchone()
        if not chat:
            raise ValueError("Retained Claude contribution lacks its canonical chat")
    else:
        chat = database.execute(
            "SELECT * FROM chats WHERE provider=? AND source_key=?", (provider, key)
        ).fetchone()
    if provider == "claude-code" and chat and not contribution:
        raise ValueError("Claude checkpoint has canonical chat but no retained contribution")
    return chat, contribution


def export_sources(database: sqlite3.Connection, writer: Writer) -> dict[str, int]:
    orphan = database.execute(
        "SELECT EXISTS(SELECT 1 FROM claude_sources c WHERE NOT EXISTS("
        "SELECT 1 FROM source_checkpoints s WHERE s.provider='claude-code' "
        "AND s.source_key=c.source_key))"
    ).fetchone()[0]
    if orphan:
        raise ValueError(
            "Retained Claude contribution lacks a source checkpoint; inspect separately"
        )
    counts = {
        "claude_contributions": 0,
        "single_source_contributions": 0,
        "empty_checkpoints": 0,
        "zero_version_checkpoints": 0,
    }
    for checkpoint in database.execute(CHECKPOINTS):
        source = source_identity(checkpoint["provider"], checkpoint["source_key"])
        stamp = {
            field: checkpoint[field]
            for field in ("size_bytes", "modified_ns", "fingerprint", "interpretation_version")
        }
        counts["zero_version_checkpoints"] += checkpoint["interpretation_version"] == 0
        chat, contribution = lookup(database, checkpoint)
        metadata = source_metadata(database, chat) if chat else None
        if metadata is not None:
            if contribution:
                for field in ("title", "project", "repository"):
                    metadata[field] = contribution[field]
                metadata["created_at"] = None
                metadata["updated_at"] = None
                metadata["enrichment"] = unknown_evidence(metadata)
                counts["claude_contributions"] += 1
            else:
                metadata["enrichment"] = metadata["enrichment"] or unknown_evidence(metadata)
                counts["single_source_contributions"] += 1
        else:
            counts["empty_checkpoints"] += 1
        writer.write({"type": "source", "source": source, "metadata": metadata, "stamp": stamp})
    export_messages(database, writer)
    for row in database.execute(
        "SELECT source_key,message_id,parent_id FROM claude_source_messages "
        "ORDER BY source_key,message_id"
    ):
        writer.write(
            {
                "type": "lineage",
                "source": source_identity("claude-code", row["source_key"]),
                "message_id": row["message_id"],
                "parent_id": row["parent_id"],
            }
        )
    for row in database.execute("SELECT * FROM silver_scans ORDER BY provider"):
        writer.write(
            {
                "type": "scan",
                "provider": row["provider"],
                "interpretation_version": row["interpretation_version"],
                "authoritative": False,
                "cutoff_modified_ns": None,
                "complete": None if row["state"] == 0 else row["state"] == 1,
            }
        )
    for row in database.execute("SELECT * FROM silver_rejections ORDER BY provider,source_key"):
        writer.write(
            {
                "type": "rejection",
                "source": source_identity(row["provider"], row["source_key"]),
                "modified_ns": row["modified_ns"],
            }
        )
    return counts


def export_messages(database: sqlite3.Connection, writer: Writer) -> None:
    for checkpoint in database.execute(CHECKPOINTS):
        source = source_identity(checkpoint["provider"], checkpoint["source_key"])
        chat, contribution = lookup(database, checkpoint)
        if contribution:
            rows = database.execute(
                "SELECT * FROM claude_source_messages WHERE source_key=? "
                "ORDER BY created_at,message_id",
                (checkpoint["source_key"],),
            )
            for ordinal, row in enumerate(rows):
                message = {
                    "id": row["message_id"],
                    "ordinal": ordinal,
                    "role": row["role"],
                    "context": context(row["parent_id"] if row["parent_id"] is not None else ""),
                    "content": silver_text(row["content_packed"]),
                    "dialogue_text": row["projection"],
                    "created_at": row["created_at"],
                    "tools": orjson.loads(row["metadata"]) if row["metadata"] else {},
                    "attachments": orjson.loads(row["attachments"]),
                }
                writer.write(
                    {
                        "type": "source_message",
                        "source": source,
                        "ordinal": ordinal,
                        "message": message,
                    }
                )
        elif chat:
            for row in database.execute(
                "SELECT * FROM messages WHERE chat_id=? ORDER BY ordinal", (chat["id"],)
            ):
                message = message_frame(row)["message"]
                message.pop("chat_id")
                message.pop("generation")
                message.pop("vector")
                message["dialogue_text"] = row["search_projection"]
                message.pop("projection")
                message["attachments"] = [
                    {"kind": "retained", "metadata": item} for item in message["attachments"]
                ]
                writer.write(
                    {
                        "type": "source_message",
                        "source": source,
                        "ordinal": row["ordinal"],
                        "message": message,
                    }
                )

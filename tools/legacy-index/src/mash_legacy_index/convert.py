"""Convert a Mash 0.3 SQLite index (schema 71) into a version-1 history archive.

Reads the index read-only and never opens a Mash service.
"""

import base64
import sqlite3
from contextlib import closing
from pathlib import Path
from urllib.parse import quote

import blake3
import orjson

from .codec import Manifest, Writer, silver_text
from .history import chat_frame, message_frame
from .memory import export_memory
from .sources import export_sources

LEGACY_SCHEMA = 71
INTERPRETATION_VERSION = 4
MAX_ATTACHMENT = 4 * 1024 * 1024


def open_legacy(path: Path) -> sqlite3.Connection:
    # mode=ro preserves WAL visibility. immutable=1 would miss committed WAL
    # history. SQLite may require existing readable -wal/-shm sidecar files.
    database = sqlite3.connect(f"file:{quote(str(path.resolve()))}?mode=ro", uri=True)
    database.row_factory = sqlite3.Row
    database.create_function("silver_text", 1, silver_text, deterministic=True)
    database.execute("PRAGMA query_only=ON")
    database.execute("BEGIN")
    version = database.execute("PRAGMA user_version").fetchone()[0]
    if version != LEGACY_SCHEMA:
        database.close()
        raise ValueError(f"Expected frozen SQLite schema 71, found {version}")
    return database


def coverage(database: sqlite3.Connection) -> tuple[str, int, dict[str, object] | None]:
    shared = database.execute("SELECT head FROM shared_head WHERE singleton=1").fetchone()
    if shared:
        head = orjson.loads(shared[0])
        return head["instance"], head["revision"], head.get("source_silver")
    instance = database.execute(
        "SELECT instance FROM local_database_identity WHERE singleton=1"
    ).fetchone()[0]
    state = database.execute(
        "SELECT revision,interpretation_version FROM silver_state WHERE singleton=1"
    ).fetchone()
    # The frozen SilverCertificate query and precedence, including zero-version
    # reread markers, are reproduced exactly from revision 44547292.
    flags = database.execute(
        """SELECT
        EXISTS(SELECT 1 FROM silver_scans WHERE state=0),
        ?1<>?2 OR EXISTS(SELECT 1 FROM silver_scans WHERE interpretation_version<>?2)
        OR EXISTS(SELECT 1 FROM source_checkpoints WHERE interpretation_version<>?2)
        OR EXISTS(SELECT 1 FROM chats c WHERE NOT EXISTS(
          SELECT 1 FROM silver_scans p WHERE p.provider=c.provider
          AND p.interpretation_version=?2)),
        EXISTS(SELECT 1 FROM silver_scans WHERE state=2),
        (SELECT count(*) FROM silver_rejections)""",
        (state[1], INTERPRETATION_VERSION),
    ).fetchone()
    completeness = "complete"
    if flags[0]:
        completeness = "pending"
    elif flags[1]:
        completeness = "unverified"
    elif flags[2] or flags[3]:
        completeness = "incomplete"
    return (
        instance,
        state[0],
        {
            "revision": state[0],
            "interpretation_version": state[1],
            "completeness": completeness,
            "rejected_sources": flags[3],
        },
    )


def export_attachments(database: sqlite3.Connection, root: Path | None, writer: Writer) -> int:
    # Deduplicate digests in SQLite's bounded temporary storage instead of a
    # corpus-sized Python set. Both canonical and older contribution blobs count.
    query = """SELECT DISTINCT digest FROM (
      SELECT json_extract(item.value,'$.digest') AS digest
      FROM messages a,json_each(a.attachments) item
      WHERE json_extract(item.value,'$.availability')='retained'
      UNION ALL
      SELECT json_extract(item.value,'$.metadata.digest') AS digest
      FROM claude_source_messages a,json_each(a.attachments) item
      WHERE json_extract(item.value,'$.kind')='retained'
        AND json_extract(item.value,'$.metadata.availability')='retained') ORDER BY digest"""
    count = 0
    for row in database.execute(query):
        digest = row[0]
        if (
            not isinstance(digest, str)
            or len(digest) != 64
            or any(c not in "0123456789abcdef" for c in digest)
        ):
            raise ValueError("Invalid retained attachment digest")
        if root is None:
            raise ValueError("Retained attachments require --attachments-dir")
        with (root / digest).open("rb") as file:
            content = file.read(MAX_ATTACHMENT + 1)
        if len(content) > MAX_ATTACHMENT or blake3.blake3(content).hexdigest() != digest:
            raise ValueError("Retained attachment integrity check failed")
        writer.write(
            {
                "type": "attachment",
                "digest": digest,
                "data": base64.b64encode(content).decode("ascii"),
            }
        )
        count += 1
    return count


def convert(
    source: Path, destination: Path, attachments: Path | None = None
) -> tuple[Manifest, dict[str, object]]:
    if source.resolve() == destination.resolve():
        raise ValueError("Archive output must be separate from the legacy database")
    with closing(open_legacy(source)) as database:
        writer = Writer(destination)
        try:
            instance, revision, certificate = coverage(database)
            owner = database.execute("SELECT id FROM record_owner WHERE singleton=1").fetchone()[0]
            memory_revision = database.execute(
                "SELECT coalesce(max(revision),0) FROM record_changes"
            ).fetchone()[0]
            writer.write(
                {
                    "type": "header",
                    "format_version": 1,
                    "source_instance": instance,
                    "revision": revision,
                    "record_owner": owner,
                    "record_revision": memory_revision,
                    "coverage": certificate,
                }
            )
            attachment_count = export_attachments(database, attachments, writer)
            for chat in database.execute("SELECT * FROM chats ORDER BY id"):
                writer.write(chat_frame(database, chat))
                for message in database.execute(
                    "SELECT * FROM messages WHERE chat_id=? ORDER BY ordinal", (chat["id"],)
                ):
                    writer.write(message_frame(message))
            for row in database.execute("SELECT * FROM tombstones ORDER BY provider,chat_id"):
                writer.write({"type": "tombstone", **dict(row)})
            contributions = export_sources(database, writer)
            omitted_receipts = export_memory(database, writer)
            manifest = writer.finish()
            missing = database.execute(
                "SELECT count(*) FROM chats WHERE source_key IS NULL"
            ).fetchone()[0]
            report = {
                "legacy_revision": "44547292",
                "schema": LEGACY_SCHEMA,
                "coverage": certificate,
                "attachments": attachment_count,
                "chats_without_native_source_identity": missing,
                **contributions,
                "memory_receipts_omitted": omitted_receipts,
                "source_paths_omitted": True,
                "transport_journals_omitted": True,
                "native_provenance_note": (
                    "Shared publication may lack native sessions and contributions. "
                    "Missing provenance remains absent. Claude per-source enrichment/timestamps "
                    "and parent-only nodes absent from SQLite cannot be recovered."
                ),
            }
            return manifest, report
        finally:
            if not writer.file.closed:
                writer.file.close()
                destination.unlink(missing_ok=True)

"""Synthetic legacy database built from the frozen released schema SQL."""

import sqlite3
from pathlib import Path

import blake3
import orjson
import zstandard

from mash_legacy_index.codec import silver_text

SCHEMAS = (
    "silver",
    "silver_indexes",
    "records",
    "record_provenance",
    "record_extractions",
    "record_kinds",
    "publication_messages",
    "chat_subagents",
    "retired_facts",
    "record_notes",
)
TEXT = "Ship safely — 東京 🥔\n" * 100


def build(root: Path) -> tuple[Path, Path, sqlite3.Connection]:
    root.mkdir(parents=True, exist_ok=True)
    source = root / "legacy.sqlite3"
    attachments = root / "attachments"
    attachments.mkdir()
    db = sqlite3.connect(source)
    db.create_function("silver_text", 1, silver_text, deterministic=True)
    db.execute("PRAGMA journal_mode=WAL")
    db.execute("PRAGMA wal_autocheckpoint=0")
    for name in SCHEMAS:
        db.executescript((Path(__file__).parent / "legacy_sql" / f"{name}.sql").read_text())
    db.execute("PRAGMA user_version=71")
    # Keep committed data in WAL while the converter opens its read-only view.
    db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    db.execute("UPDATE silver_state SET revision=17,interpretation_version=4")
    db.execute("UPDATE local_database_identity SET instance='legacy-local-identity'")
    db.execute("UPDATE record_owner SET id='legacy-owner'")
    db.execute(
        "INSERT INTO chats(id,provider,title,source_key,source_session) "
        "VALUES('chat','codex','A title','file:/native/codex.jsonl','native-session')"
    )
    db.execute(
        "INSERT INTO chats(id,provider,title,source_key) "
        "VALUES('claude-chat','claude-code','Claude','file:/native/claude.jsonl')"
    )
    db.execute(
        "INSERT INTO chat_subagents(chat_id,parent_chat_id,label,role,depth,finished,"
        "spawn_call_id) "
        "VALUES('chat','parent-chat','Helper','worker',2,1,'call-1')"
    )
    db.execute("INSERT INTO chat_ssh_copies VALUES('chat')")
    blob = b"Retained UTF-8 bytes\n"
    digest = blake3.blake3(blob).hexdigest()
    (attachments / digest).write_bytes(blob)
    metadata = {
        "id": digest,
        "name": "note.txt",
        "media_type": "text/plain",
        "availability": "retained",
        "bytes": len(blob),
        "digest": digest,
        "redacted": True,
    }
    tools = {"model": {"observed": "synthetic-model"}}
    for index, (message_id, parent, text) in enumerate(
        [("root", "", TEXT), ("left", "root", "left branch"), ("right", "root", "right branch")]
    ):
        db.execute(
            "INSERT INTO messages(id,chat_id,ordinal,role,context_parent,content_packed,"
            "created_at,metadata,attachments) VALUES(?,?,?,?,?,?,?,?,?)",
            (
                message_id,
                "chat",
                index,
                "user" if index == 0 else "assistant",
                parent,
                zstandard.ZstdCompressor().compress(text.encode()),
                1000 + index,
                orjson.dumps(tools).decode() if index else None,
                orjson.dumps([metadata]).decode() if index == 0 else "[]",
            ),
        )
    db.execute(
        "INSERT INTO messages(id,chat_id,ordinal,role,context_parent,content_packed) "
        "VALUES('claude-root','claude-chat',0,'user','','Claude source')"
    )
    db.execute(
        "INSERT INTO claude_sources VALUES('file:/native/claude.jsonl','/native/claude.jsonl',"
        "'claude-chat','Claude',NULL,NULL)"
    )
    db.execute(
        "INSERT INTO claude_source_messages(source_key,message_id,parent_id,role,content_packed) "
        "VALUES('file:/native/claude.jsonl','claude-root',NULL,'user','Claude source')"
    )
    db.execute(
        "UPDATE claude_source_messages SET attachments=?",
        (orjson.dumps([{"kind": "retained", "metadata": metadata}]).decode(),),
    )
    for provider, key, version in [
        ("codex", "file:/native/codex.jsonl", 0),
        ("claude-code", "file:/native/claude.jsonl", 4),
    ]:
        db.execute(
            "INSERT INTO source_checkpoints VALUES(?,?,?,10,100,'old-fingerprint',?)",
            (provider, key, key[5:], version),
        )
        db.execute("INSERT INTO silver_scans VALUES(?,4,1)", (provider,))
    db.execute(
        "INSERT INTO silver_rejections "
        "VALUES('codex','file:/native/broken.jsonl','/native/broken.jsonl',123)"
    )
    db.execute("INSERT INTO tombstones VALUES('codex','forgotten-chat',456)")
    scope = '{"kind":"personal"}'
    body = {
        "statement": "Ship safely",
        "details": {"kind": "note", "state": "active"},
        "rationale": "",
        "review": "established",
        "effective_at": None,
        "recorded_by": "fixture",
    }
    db.execute(
        "INSERT INTO records VALUES('record/legacy-owner/one','legacy-owner','note',?,1,0)",
        (scope,),
    )
    db.execute(
        "INSERT INTO record_revisions VALUES('record/legacy-owner/one',1,?,999)",
        (orjson.dumps(body).decode(),),
    )
    db.execute(
        "INSERT INTO record_evidence VALUES('record/legacy-owner/one',1,0,'chat','root',?,"
        "'Ship safely','endorsement','user')",
        (blake3.blake3(TEXT.encode()).hexdigest(),),
    )
    db.execute("INSERT INTO record_confirmations VALUES('record/legacy-owner/one',1,'root',1000)")
    db.execute("UPDATE records SET revision=2 WHERE id='record/legacy-owner/one'")
    revised_body = {**body, "statement": "Ship safely and preserve history"}
    db.execute(
        "INSERT INTO record_revisions VALUES('record/legacy-owner/one',2,?,1001)",
        (orjson.dumps(revised_body).decode(),),
    )
    db.execute(
        "INSERT INTO record_evidence VALUES('record/legacy-owner/one',2,0,'chat','root',?,"
        "'Ship safely','endorsement','user')",
        (blake3.blake3(TEXT.encode()).hexdigest(),),
    )
    db.execute(
        "INSERT INTO records VALUES('record/legacy-owner/two','legacy-owner','note',?,1,0)",
        (scope,),
    )
    db.execute(
        "INSERT INTO record_revisions VALUES('record/legacy-owner/two',1,?,999)",
        (orjson.dumps(body).decode(),),
    )
    db.execute(
        "INSERT INTO record_evidence VALUES('record/legacy-owner/two',1,0,'chat','root',?,"
        "'Ship safely','endorsement','user')",
        (blake3.blake3(TEXT.encode()).hexdigest(),),
    )
    db.execute(
        "INSERT INTO record_links "
        "VALUES('record/legacy-owner/one','record/legacy-owner/two','supports')"
    )
    receipt = {
        "record_id": "record/legacy-owner/one",
        "revision": 1,
        "related": None,
        "reused": False,
    }
    fingerprint = blake3.blake3(b"operation").hexdigest()
    db.execute(
        "INSERT INTO record_operations VALUES('operation',?,?)",
        (fingerprint, orjson.dumps(receipt).decode()),
    )
    db.execute(
        "INSERT INTO record_extractions VALUES('extraction',?,?)",
        (
            fingerprint,
            orjson.dumps({"source_fingerprint": fingerprint, "records": [receipt]}).decode(),
        ),
    )
    db.execute("INSERT INTO record_checkpoints VALUES(?,'chat',?)", (scope, fingerprint))
    db.execute(
        "INSERT INTO records "
        "VALUES('record/legacy-owner/forgotten','legacy-owner','note','null',2,1)"
    )
    db.commit()
    return source, attachments, db

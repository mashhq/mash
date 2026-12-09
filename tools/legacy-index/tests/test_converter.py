import base64
import sqlite3
from pathlib import Path

import blake3
import orjson
import pytest
import zstandard
from fixture import TEXT, build
from roundtrip import normalized

from mash_legacy_index.codec import silver_text
from mash_legacy_index.convert import convert, open_legacy


def test_roundtrip_normalization_preserves_branch_and_false_values():
    opaque = {"input": {"empty": [], "object": {}, "null": None, "nul": "a\x00b"}}
    assert normalized(opaque) == opaque
    assert normalized({"input": {}}) == {"input": {}}
    assert normalized({"input": []}) == {"input": []}
    assert normalized({"context": {"kind": "linear"}, "tools": {}, "attachments": []}) == {}
    assert normalized({"context": {"kind": "root"}, "closed": False, "ordinal": 0}) == {
        "context": {"kind": "root"},
        "closed": False,
        "ordinal": 0,
    }
    assert normalized({"context": {"kind": "parent", "id": "root"}}) == {
        "context": {"kind": "parent", "id": "root"},
    }


def frames(path: Path) -> list[dict]:
    return [orjson.loads(line) for line in path.read_bytes().splitlines()]


def test_wal_conversion_preserves_canonical_identity_bytes_and_source_markers(tmp_path: Path):
    source, attachments, writer = build(tmp_path)
    before = source.read_bytes()
    wal = Path(str(source) + "-wal")
    wal_before = wal.read_bytes()
    output = tmp_path / "archive.ndjson"
    manifest, report = convert(source, output, attachments)
    assert source.read_bytes() == before
    assert wal.read_bytes() == wal_before
    assert manifest.messages == 4 and manifest.chats == 2
    assert manifest.digest == blake3.blake3(output.read_bytes()).hexdigest()
    assert output.stat().st_mode & 0o777 == 0o600
    rows = frames(output)
    phases = {
        name: phase
        for phase, names in enumerate(
            [
                ["header"],
                ["attachment"],
                ["chat", "message"],
                ["tombstone"],
                ["source"],
                ["source_message"],
                ["lineage"],
                ["scan"],
                ["rejection"],
                ["memory"],
                ["end"],
            ]
        )
        for name in names
    }
    order = [phases[row["type"]] for row in rows]
    assert order == sorted(order)
    messages = [row["message"] for row in rows if row["type"] == "message"]
    assert {row["id"] for row in messages} == {"root", "left", "right", "claude-root"}
    assert next(row for row in messages if row["id"] == "root")["content"].encode() == TEXT.encode()
    assert next(row for row in messages if row["id"] == "right")["context"] == {
        "kind": "parent",
        "id": "root",
    }
    assert (
        next(row for row in messages if row["id"] == "left")["tools"]["model"]["observed"]
        == "synthetic-model"
    )
    chat = next(row for row in rows if row["type"] == "chat" and row["chat"]["id"] == "chat")
    assert chat["ssh_copy"] and chat["source_session"] == "native-session"
    assert chat["chat"]["subagent"]["parent_chat_id"] == "parent-chat"
    blob = next(row for row in rows if row["type"] == "attachment")
    assert base64.b64decode(blob["data"]) == (attachments / blob["digest"]).read_bytes()
    assert report["zero_version_checkpoints"] == 1
    assert rows[0]["coverage"]["completeness"] == "unverified"
    assert (
        next(
            row for row in rows if row["type"] == "source" and row["source"]["provider"] == "codex"
        )["stamp"]["interpretation_version"]
        == 0
    )
    assert any(
        row["type"] == "memory"
        and row["row"]["type"] == "evidence"
        and row["row"]["source"]["fingerprint"] == blake3.blake3(TEXT.encode()).hexdigest()
        for row in rows
    )
    prefix = b"".join(output.read_bytes().splitlines(keepends=True)[:-1])
    assert rows[-1]["digest"] == blake3.blake3(prefix).hexdigest()
    writer.close()


def test_read_only_handle_rejects_writes_and_unknown_schema(tmp_path: Path):
    source, _, writer = build(tmp_path)
    reader = open_legacy(source)
    with pytest.raises(sqlite3.OperationalError, match="readonly"):
        reader.execute("DELETE FROM chats")
    reader.close()
    writer.execute("PRAGMA user_version=72")
    writer.commit()
    with pytest.raises(ValueError, match="found 72"):
        convert(source, tmp_path / "absent.ndjson")
    assert not (tmp_path / "absent.ndjson").exists()
    writer.close()


def test_missing_or_corrupted_blob_fails_without_partial_output(tmp_path: Path):
    source, attachments, writer = build(tmp_path)
    output = tmp_path / "archive.ndjson"
    with pytest.raises(ValueError, match="attachments-dir"):
        convert(source, output)
    assert not output.exists()
    next(attachments.iterdir()).write_bytes(b"corrupt")
    with pytest.raises(ValueError, match="integrity"):
        convert(source, output, attachments)
    assert not output.exists()
    writer.close()


def test_existing_output_and_input_remain_untouched(tmp_path: Path):
    source, attachments, writer = build(tmp_path)
    output = tmp_path / "archive.ndjson"
    output.write_bytes(b"retained")
    with pytest.raises(FileExistsError):
        convert(source, output, attachments)
    assert output.read_bytes() == b"retained"
    with pytest.raises(ValueError, match="separate"):
        convert(source, source, attachments)
    writer.close()


def test_shared_database_keeps_unknown_native_provenance(tmp_path: Path):
    source, attachments, writer = build(tmp_path)
    writer.execute("DELETE FROM claude_source_messages")
    writer.execute("DELETE FROM claude_sources")
    writer.execute("DELETE FROM source_checkpoints")
    writer.execute("UPDATE chats SET source_key=NULL,source_session=NULL")
    writer.execute(
        "INSERT INTO shared_head VALUES(1,?)",
        (orjson.dumps({"instance": "published-instance", "revision": 9}).decode(),),
    )
    writer.commit()
    output = tmp_path / "archive.ndjson"
    _, report = convert(source, output, attachments)
    rows = frames(output)
    assert rows[0]["coverage"] is None
    assert rows[0]["source_instance"] == "published-instance"
    assert report["chats_without_native_source_identity"] == 2
    assert not any(row["type"] in {"source", "source_message", "lineage"} for row in rows)
    writer.close()


def test_packed_codec_preserves_utf8_and_rejects_corruption():
    assert silver_text(zstandard.ZstdCompressor().compress(TEXT.encode())) == TEXT
    assert silver_text("literal") == "literal"
    with pytest.raises(zstandard.ZstdError):
        silver_text(b"invalid-zstd")
    with pytest.raises(UnicodeDecodeError):
        silver_text(zstandard.ZstdCompressor().compress(b"\xff"))


def test_orphaned_contribution_fails_without_silently_discarding_it(tmp_path: Path):
    source, attachments, writer = build(tmp_path)
    writer.execute("DELETE FROM source_checkpoints WHERE provider='claude-code'")
    writer.commit()
    output = tmp_path / "archive.ndjson"
    with pytest.raises(ValueError, match="lacks a source checkpoint"):
        convert(source, output, attachments)
    assert not output.exists()
    writer.close()


def test_receipt_for_a_deleted_record_is_left_out_and_counted(tmp_path: Path):
    source, attachments, writer = build(tmp_path)
    receipt = {"record_id": "record/legacy-owner/deleted", "revision": 1, "related": None}
    writer.execute(
        "INSERT INTO record_operations VALUES('operation-deleted','digest',?)",
        (orjson.dumps(receipt).decode(),),
    )
    writer.execute(
        "INSERT INTO record_extractions VALUES('extraction-deleted','digest',?)",
        (orjson.dumps({"records": [receipt]}).decode(),),
    )
    writer.commit()
    output = tmp_path / "archive.ndjson"
    _, report = convert(source, output, attachments)
    receipts = {
        row["row"]["id"]
        for row in frames(output)
        if row["type"] == "memory" and row["row"]["type"].endswith("operation")
    }
    assert receipts == {"operation", "extraction"}
    assert report["memory_receipts_omitted"] == 2
    writer.close()

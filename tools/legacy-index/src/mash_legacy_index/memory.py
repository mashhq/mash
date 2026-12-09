"""Direct mapping of schema-71 canonical memory transfer rows."""

import sqlite3

import orjson

from .codec import Writer


def export_memory(database: sqlite3.Connection, writer: Writer) -> int:
    """Write the memory rows and return how many dangling receipts were left out."""

    def emit(row_type: str, **fields: object) -> None:
        writer.write({"type": "memory", "row": {"type": row_type, **fields}})

    for row in database.execute("SELECT * FROM records ORDER BY id"):
        emit(
            "header",
            id=row["id"],
            owner=row["owner"],
            kind=row["kind"],
            scope=orjson.loads(row["scope"]),
            revision=row["revision"],
            forgotten=bool(row["forgotten"]),
        )
    for row in database.execute("SELECT * FROM record_revisions ORDER BY record_id,revision"):
        emit(
            "revision",
            id=row["record_id"],
            revision=row["revision"],
            body=orjson.loads(row["body"]),
            recorded_at=row["recorded_at"],
        )
    for row in database.execute(
        "SELECT * FROM record_evidence ORDER BY record_id,revision,position"
    ):
        source = {
            key: row[key]
            for key in ("chat_id", "message_id", "fingerprint", "quote", "purpose", "source_role")
        }
        emit(
            "evidence",
            id=row["record_id"],
            revision=row["revision"],
            position=row["position"],
            source=source,
        )
    for row in database.execute("SELECT * FROM record_links ORDER BY source_id,target_id,relation"):
        emit("link", link=dict(row))
    for row in database.execute(
        "SELECT * FROM record_confirmations ORDER BY record_id,revision,message_id"
    ):
        emit(
            "confirmation",
            id=row["record_id"],
            revision=row["revision"],
            message_id=row["message_id"],
            confirmed_at=row["confirmed_at"],
        )
    revisions = {row["id"]: row["revision"] for row in database.execute("SELECT * FROM records")}
    omitted = 0
    for table, kind in [
        ("record_operations", "operation"),
        ("record_extractions", "extraction_operation"),
    ]:
        for row in database.execute(f"SELECT * FROM {table} ORDER BY operation_id"):
            result = orjson.loads(row["result"])
            if not receipt_resolves(result, kind, revisions):
                omitted += 1
                continue
            emit(kind, id=row["operation_id"], digest=row["request_digest"], result=result)
    for row in database.execute("SELECT * FROM record_checkpoints ORDER BY scope,chat_id"):
        emit(
            "checkpoint",
            scope=orjson.loads(row["scope"]),
            chat_id=row["chat_id"],
            source_fingerprint=row["source_fingerprint"],
        )
    return omitted


def receipt_resolves(result: dict, kind: str, revisions: dict[str, int]) -> bool:
    """Whether every record a receipt names still exists at that revision or later.

    A receipt only lets a retried request return its first answer, so one that
    names a deleted record cannot be replayed. The service rejects such an
    archive; the converter leaves the receipt out and reports the count.
    """
    receipts = result.get("records", []) if kind == "extraction_operation" else [result]
    for receipt in receipts:
        related = receipt.get("related") or {}
        targets = [(receipt.get("record_id"), receipt.get("revision"))]
        if related.get("id") is not None:
            targets.append((related["id"], related.get("revision")))
        for record_id, revision in targets:
            if not isinstance(revision, int) or revision < 1:
                return False
            if revisions.get(record_id, 0) < revision:
                return False
    return True

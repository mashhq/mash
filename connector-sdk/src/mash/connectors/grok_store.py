"""Grok store layer split from grok for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

import hashlib
import sqlite3
from pathlib import Path
from typing import Any

from mash.connectors.common import (
    sqlite_read_only,
)

from .grok_fields import (
    _HardError,
    _invalid,
    _opt_str,
    _parse_json,
    _req_dict,
    _req_int,
    _req_str,
)
from .grok_proto import (
    _decode_root,
    _Fields,
    _inspect,
    _parse_fields,
    _ProtoRoot,
)

_FIELD_BUDGET = 65_536

_STORE_BUDGET = 64 * 1024 * 1024


def _tables(connection: sqlite3.Connection) -> set[str]:
    rows = connection.execute(
        "SELECT name FROM sqlite_master WHERE type='table' "
        "AND name IN ('meta','blobs','ItemTable','cursorDiskKV')"
    ).fetchall()
    return {row[0] for row in rows}


def _has_manifest(connection: sqlite3.Connection) -> bool:
    try:
        row = connection.execute(
            "SELECT EXISTS(SELECT 1 FROM ItemTable WHERE key=?)",
            ("agentHost:sessionManifest",),
        ).fetchone()
    except sqlite3.Error:
        return False
    return bool(row and row[0])


def _format(path: Path) -> str:
    """cursor.rs::format with the TG-008 Grok arm: agent | ide | grok | workspace."""

    connection = sqlite_read_only(path)
    try:
        names = _tables(connection)
        agent = "meta" in names and "blobs" in names
        pair = "ItemTable" in names and "cursorDiskKV" in names
        if agent and not pair:
            return "agent"
        if pair and not agent:
            return "grok" if _has_manifest(connection) else "ide"
        if not agent and not pair and names == {"ItemTable"}:
            return "workspace"
        raise _invalid("unsupported or ambiguous Cursor storage schema")
    finally:
        connection.close()


class _BlobStore:
    """The bounded content-addressed blob reads both native stores share."""

    def __init__(self, connection: sqlite3.Connection) -> None:
        self.connection = connection
        self.remaining = _STORE_BUDGET
        self.reads = 0

    def _spend(self, data: bytes) -> bytes:
        self.remaining -= len(data)
        if self.remaining < 0:
            raise _invalid("reachable history exceeds the 64 MiB read budget")
        return data


class _AgentStore(_BlobStore):
    def __init__(self, path: Path) -> None:
        connection = sqlite_read_only(path)
        super().__init__(connection)
        version = connection.execute("PRAGMA user_version").fetchone()[0]
        if version != 1:
            connection.close()
            raise _invalid("Cursor Agent: unsupported native Agent store version")

    def close(self) -> None:
        self.connection.close()

    def metadata(self) -> dict[str, Any]:
        row = self.connection.execute(
            "SELECT CASE WHEN length(value)<=16777216 THEN value END "
            "FROM meta WHERE key='0'"
        ).fetchone()
        if row is None or row[0] is None:
            raise _invalid("Cursor Agent: missing or oversized native metadata")
        try:
            raw = bytes.fromhex(row[0])
        except ValueError:
            raise _invalid("Cursor Agent: invalid native metadata encoding") from None
        record = _req_dict(_parse_json(raw), "native metadata")
        metadata: dict[str, Any] = {
            "agent_id": _req_str(record, "agentId", "metadata"),
            "latest_root_blob_id": _req_str(record, "latestRootBlobId", "metadata"),
            "name": _req_str(record, "name", "metadata"),
            "created_at": _req_int(record, "createdAt", "metadata"),
        }
        child = record.get("subagentInfo")
        if child is not None:
            child = _req_dict(child, "subagentInfo")
            metadata["subagent"] = {
                key: _req_str(child, key, "subagentInfo")
                for key in (
                    "parentAgentId",
                    "rootParentAgentId",
                    "toolCallId",
                    "type",
                )
            }
        if not metadata["agent_id"].strip() or metadata["created_at"] < 0:
            raise _invalid("Cursor Agent: invalid native session identity or timestamp")
        if "subagent" in metadata and any(
            not value.strip() for value in metadata["subagent"].values()
        ):
            raise _invalid("Cursor Agent: invalid native subagent metadata")
        return metadata

    def blob(self, blob_id: bytes) -> bytes:
        if len(blob_id) != 32 or self.reads == 65_536:
            raise _invalid(
                "Cursor Agent: invalid blob identity or too many reachable blobs"
            )
        self.reads += 1
        row = self.connection.execute(
            "SELECT CASE WHEN length(data)<=8388608 THEN data END "
            "FROM blobs WHERE id=?",
            (blob_id.hex(),),
        ).fetchone()
        if row is None or row[0] is None:
            raise _invalid("Cursor Agent: missing or oversized reachable blob")
        data = bytes(row[0])
        self._spend(data)

        if hashlib.sha256(data).digest() != blob_id:
            raise _invalid("Cursor Agent: reachable blob digest mismatch")
        return data

    def protobuf_fields(self, blob_id: bytes, nested: tuple[int, ...]) -> _Fields:
        data = self.blob(blob_id)
        _inspect(data, nested, [_FIELD_BUDGET])
        return _parse_fields(data)


class _GrokStore(_BlobStore):
    def __init__(self, path: Path) -> None:
        super().__init__(sqlite_read_only(path))

    def close(self) -> None:
        self.connection.close()

    def manifest(self) -> dict[str, Any]:
        row = self.connection.execute(
            "SELECT CASE WHEN length(CAST(value AS BLOB))<=1048576 "
            "THEN CAST(value AS BLOB) END FROM ItemTable WHERE key=?",
            ("agentHost:sessionManifest",),
        ).fetchone()
        if row is None or row[0] is None:
            raise _invalid("Grok Build: missing or oversized session manifest")
        record = _req_dict(_parse_json(bytes(row[0])), "session manifest")
        manifest: dict[str, Any] = {
            "session_id": _req_str(record, "sessionId", "manifest"),
            "created_at_ms": _req_int(record, "createdAtMs", "manifest"),
            "latest_root_blob_id_hex": _opt_str(
                record, "latestRootBlobIdHex", "manifest"
            ),
        }
        if not manifest["session_id"].strip() or manifest["created_at_ms"] < 0:
            raise _invalid("Grok Build: invalid session identity or timestamp")
        return manifest

    def blob(self, blob_id: bytes) -> bytes:
        if len(blob_id) != 32 or self.reads == 65_536:
            raise _invalid(
                "Grok Build: invalid blob identity or too many reachable blobs"
            )
        self.reads += 1
        row = self.connection.execute(
            "SELECT CASE WHEN length(CAST(value AS BLOB))<=8388608 "
            "THEN CAST(value AS BLOB) END FROM cursorDiskKV WHERE key=?",
            (f"agentKv:blob:{blob_id.hex()}",),
        ).fetchone()
        if row is None or row[0] is None:
            raise _invalid("Grok Build: missing or oversized reachable blob")
        data = bytes(row[0])
        self._spend(data)

        if hashlib.sha256(data).digest() != blob_id:
            raise _invalid("Grok Build: reachable blob digest mismatch")
        return data

    def root(self, blob_id: bytes) -> _ProtoRoot:
        data = self.blob(blob_id)
        try:
            _inspect(data, (21,), [_FIELD_BUDGET])
        except _HardError:
            raise _invalid(
                "Grok Build: invalid root or protobuf field limit exceeded"
            ) from None
        return _decode_root(data)

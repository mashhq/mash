"""Copilot chat fields layer split from copilot_chat for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

import json
from typing import Any, TypeGuard

from mash.connectors.common import (
    MAX_RECORD_BYTES,
)

_MAX_DEPTH = 128

_MAX_NODES = 65_536


class _HardError(Exception):
    """A parse failure the Rust reader reports as `failed/read_failed`."""


def _invalid(message: str) -> _HardError:
    return _HardError(f"Copilot Chat: {message}")


def _parse_json(data: bytes) -> Any:
    if len(data) > MAX_RECORD_BYTES:
        raise _invalid("provider JSON exceeds the 8 MiB ingestion limit")
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        raise _invalid("provider history contains invalid UTF-8") from None

    def _constant(value: str) -> Any:
        raise ValueError(value)

    try:
        value = json.loads(text, parse_constant=_constant)
    except (ValueError, RecursionError):
        raise _invalid("invalid provider JSON") from None
    _check_structure(value)
    return value


def _check_structure(value: Any) -> None:
    """Node-count and depth budget of `records::json::validate`."""

    remaining = _MAX_NODES
    stack: list[tuple[Any, int]] = [(value, 1)]
    while stack:
        node, depth = stack.pop()
        if depth > _MAX_DEPTH:
            raise _invalid("provider JSON exceeds the structural ingestion limit")
        remaining -= 1
        if remaining < 0:
            raise _invalid("provider JSON exceeds the structural ingestion limit")
        if isinstance(node, dict):
            for _key, item in node.items():
                remaining -= 1  # keys are nodes too
                if remaining < 0:
                    raise _invalid(
                        "provider JSON exceeds the structural ingestion limit"
                    )
                stack.append((item, depth + 1))
        elif isinstance(node, list):
            stack.extend((item, depth + 1) for item in node)


def _is_int(value: object) -> TypeGuard[int]:
    return type(value) is int


def _req_str(record: dict[str, Any], key: str) -> str:
    value = record.get(key)
    if not isinstance(value, str):
        raise _invalid(f"invalid provider JSON schema: {key}")
    return value


def _opt_str(record: dict[str, Any], key: str) -> str | None:
    value = record.get(key)
    if value is None:
        return None
    if not isinstance(value, str):
        raise _invalid(f"invalid provider JSON schema: {key}")
    return value


def _req_i64(record: dict[str, Any], key: str) -> int:
    value = record.get(key)
    if not _is_int(value) or not -(2**63) <= value < 2**63:
        raise _invalid(f"invalid provider JSON schema: {key}")
    return value


def _opt_i64(record: dict[str, Any], key: str) -> int | None:
    value = record.get(key)
    if value is None:
        return None
    if not _is_int(value) or not -(2**63) <= value < 2**63:
        raise _invalid(f"invalid provider JSON schema: {key}")
    return value


def _opt_u32(record: dict[str, Any], key: str) -> int | None:
    value = record.get(key)
    if value is None:
        return None
    if not _is_int(value) or not 0 <= value < 2**32:
        raise _invalid(f"invalid provider JSON schema: {key}")
    return value


def _default_bool(record: dict[str, Any], key: str) -> bool:
    value = record.get(key)
    if value is None:
        return False
    if type(value) is not bool:
        raise _invalid(f"invalid provider JSON schema: {key}")
    return value


def _req_dict(value: object, what: str) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise _invalid(f"invalid provider JSON schema: {what}")
    return value

"""Grok fields layer split from grok for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

import json
from collections.abc import Iterator
from pathlib import Path
from typing import Any
from urllib.parse import unquote_to_bytes, urlsplit

from mash.connectors.common import (
    MAX_RECORD_BYTES,
)

_ABSENT: Any = object()

_MAX_DEPTH = 128

_MAX_NODES = 65_536


class _HardError(Exception):
    """A parse failure the Rust reader reports as `failed/read_failed`."""


def _invalid(message: str) -> _HardError:
    return _HardError(message)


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
                remaining -= 1
                if remaining < 0:
                    raise _invalid(
                        "provider JSON exceeds the structural ingestion limit"
                    )
                stack.append((item, depth + 1))
        elif isinstance(node, list):
            stack.extend((item, depth + 1) for item in node)


def _is_int(value: object) -> bool:
    return type(value) is int


def _req_dict(value: Any, what: str) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise _invalid(f"{what} is not an object")
    return value


def _req_str(record: dict[str, Any], key: str, what: str) -> str:
    value = record.get(key, _ABSENT)
    if not isinstance(value, str):
        raise _invalid(f"{what} field {key} is not a string")
    return value


def _opt_str(record: dict[str, Any], key: str, what: str) -> str | None:
    value = record.get(key)
    if value is None:
        return None
    if not isinstance(value, str):
        raise _invalid(f"{what} field {key} is not a string")
    return value


def _req_int(record: dict[str, Any], key: str, what: str) -> int:
    value = record.get(key, _ABSENT)
    if not _is_int(value):
        raise _invalid(f"{what} field {key} is not an integer")
    return value  # type: ignore[return-value]


def _opt_int(record: dict[str, Any], key: str, what: str) -> int | None:
    value = record.get(key)
    if value is None:
        return None
    if not _is_int(value):
        raise _invalid(f"{what} field {key} is not an integer")
    return value  # type: ignore[return-value]


def _opt_bool(record: dict[str, Any], key: str, what: str) -> bool | None:
    value = record.get(key)
    if value is None:
        return None
    if type(value) is not bool:
        raise _invalid(f"{what} field {key} is not a boolean")
    return value


def _def_bool(record: dict[str, Any], key: str, what: str) -> bool:
    value = record.get(key, False)
    if type(value) is not bool:
        raise _invalid(f"{what} field {key} is not a boolean")
    return value


def _label(value: str | None) -> str | None:
    """cursor::label: control characters become spaces; blank/oversized is none."""

    if value is None:
        return None
    # Rust `char::is_control` covers the Cc category only.
    label = "".join(" " if _is_control(char) else char for char in value).strip()
    if not label or len(label.encode()) > 4096:
        return None
    return label


def _is_control(char: str) -> bool:
    code = ord(char)
    return code < 32 or 127 <= code <= 159


def _is_drive_path(path: str) -> bool:
    return (
        len(path) >= 3
        and path[0].isascii()
        and path[0].isalpha()
        and path[1] == ":"
        and path[2] in "\\/"
    )


def _upper_drive(path: str) -> str:
    if _is_drive_path(path):
        return path[0].upper() + path[1:]
    return path


def _percent_decode(text: str) -> str | None:
    try:
        return unquote_to_bytes(text).decode("utf-8")
    except (UnicodeDecodeError, ValueError):
        return None


def _uri_path(path: str) -> str | None:
    if not path.startswith("/"):
        return None
    return path


def _file_uri_path(uri: str) -> str | None:
    """platform::file_uri_path on a non-Windows reader."""

    try:
        parts = urlsplit(uri)
    except ValueError:
        return None
    if parts.scheme != "file":
        return None
    if parts.netloc not in ("", "localhost"):
        return None
    decoded = _percent_decode(parts.path)
    if decoded is None or not decoded.startswith("/"):
        return None
    return _upper_drive(decoded)


def _unique(values: Iterator[str]) -> str | None:
    found = set(values)
    if len(found) == 1:
        return found.pop()
    return None


def _modified_ms(path: Path) -> int | None:
    try:
        return path.stat().st_mtime_ns // 1_000_000
    except OSError:
        return None


def _session_scope(path: Path, agent_id: str) -> str:
    grandparent = path.parent.parent
    if grandparent == path.parent or grandparent == grandparent.parent:
        return agent_id
    folder = grandparent.name
    if not folder:
        return agent_id
    return f"{folder}/{agent_id}"

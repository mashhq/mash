"""GROK file-part labels against ``cursor/text.rs``.

``filename.as_deref().unwrap_or("attachment")`` substitutes only when the
name is absent. An explicit empty name stays empty. Rust's canonical
``String`` then charges 8 B, not the 32 B capacity of ``File: attachment\\n``.
"""

from __future__ import annotations

import json

from mash.connectors.grok_agent import _Accumulator
from mash.connectors.grok_decode import _decode_message
from mash.connectors.grok_recorded import _entries


def _file_message(filename: str | None):
    part: dict[str, str] = {"type": "file"}
    if filename is not None:
        part["filename"] = filename
    body = {"role": "user", "content": [part]}
    return _decode_message(json.dumps(body).encode())


def _charge(filename: str | None) -> tuple[str, int, int]:
    message = _file_message(filename)
    (entry,) = _entries(message)
    account = _Accumulator("cursor", "session")
    account.push_entries(message, [entry], hidden=False, created_at=1)
    return entry.canonical, entry.canonical_capacity, account.retained


def test_explicit_empty_filename_charges_eight_bytes() -> None:
    canonical, capacity, retained = _charge("")
    assert canonical == "File: \n"
    assert capacity == 8
    assert retained == 8 + 512


def test_absent_filename_still_charges_the_attachment_label() -> None:
    canonical, capacity, retained = _charge(None)
    assert canonical == "File: attachment\n"
    assert capacity == 32
    assert retained == 32 + 512

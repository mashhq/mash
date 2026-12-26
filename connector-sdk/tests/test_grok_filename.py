"""GROK file-part filenames against cursor/text.rs.

``filename.as_deref().unwrap_or("attachment")`` substitutes only when
the filename is absent. An explicit empty name stays empty. Rust then
builds the canonical line with ``push_str`` of ``"File: "`` (6 bytes,
allocated to the 8-byte minimum) plus a newline that still fits, so the
line charges 8 bytes. Substituting ``attachment`` grows that line to a
32-byte allocation.
"""

import json

from mash.connectors.grok_decode import _decode_message
from mash.connectors.grok_recorded import _entries


def _file_message(filename: str | None) -> bytes:
    part: dict[str, str] = {"type": "file"}
    if filename is not None:
        part["filename"] = filename
    return json.dumps({"role": "user", "content": [part]}).encode()


def _rust_line_capacity(canonical: str) -> int:
    """Capacity of ``push_str(line); push('\\n')`` from an empty string."""

    line = canonical[:-1]
    assert canonical.endswith("\n") and line == canonical.removesuffix("\n")
    capacity = 0
    length = 0
    for chunk in (line.encode(), b"\n"):
        if length + len(chunk) > capacity:
            capacity = max(capacity * 2, length + len(chunk))
            capacity = max(8, capacity)
        length += len(chunk)
    return capacity


def test_empty_filename_charges_eight_bytes_not_the_attachment_name() -> None:
    empty = _entries(_decode_message(_file_message("")))[0]
    missing = _entries(_decode_message(_file_message(None)))[0]

    assert empty.canonical == "File: \n"
    assert _rust_line_capacity(empty.canonical) == 8
    assert missing.canonical == "File: attachment\n"
    assert _rust_line_capacity(missing.canonical) == 32

"""An explicit empty Grok filename stays empty.

Rust `Option::unwrap_or` substitutes only for `None`: a missing name
renders `File: attachment\\n` and an explicit `""` renders `File: \\n`.
The line is `push_str("File: {name}")` then `push('\\n')` on an empty
`String`. Alloc growth (minimum 8, then doubling) makes
`String::capacity` 8 for the empty name and 32 for `attachment`.
Retained message text is charged that way at
`crates/mash-ingest/src/messages.rs` line 91
(`message.content.capacity()`). `part.filename or "attachment"`
conflated absence with `""` and charged 32.
"""

import json

from mash.connectors.grok_decode import _decode_message
from mash.connectors.grok_recorded import _entries


def _rust_line_capacity(canonical: str) -> int:
    """`String::capacity` after `push_str(line); push('\\n')` onto an empty String.

    Alloc's amortized growth for `u8` starts at 8 and then doubles. That is
    the charge `text.canonical.capacity()` records for a lone file part.
    """

    def grow(cap: int, needed: int) -> int:
        if needed <= cap:
            return cap
        return max(cap * 2, needed, 8)

    line = len(canonical.removesuffix("\n").encode())
    return grow(grow(0, line), line + 1)


def _canonical(part: dict[str, object]) -> str:
    message = _decode_message(json.dumps({"role": "user", "content": [part]}).encode())
    (entry,) = _entries(message)
    return entry.canonical


def test_explicit_empty_filename_charges_eight_bytes() -> None:
    canonical = _canonical({"type": "file", "filename": ""})
    assert canonical == "File: \n"
    assert _rust_line_capacity(canonical) == 8


def test_missing_filename_still_charges_the_attachment_fallback() -> None:
    canonical = _canonical({"type": "file"})
    assert canonical == "File: attachment\n"
    assert _rust_line_capacity(canonical) == 32

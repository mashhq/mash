"""An explicit empty Grok filename stays empty.

`cursor/text.rs` uses `filename.as_deref().unwrap_or("attachment")`, so a
missing name renders `File: attachment\\n` and an explicit `""` renders
`File: \\n`. The Rust reader then charges `String::capacity()` of that
line: 8 bytes for the empty name, 32 for the `attachment` fallback.
`part.filename or "attachment"` used to conflate the two and charge 32.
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

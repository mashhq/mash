"""An explicit empty Grok filename stays empty.

A missing filename is the label `attachment`, so the line is
`File: attachment\\n` (17 bytes). An explicit empty name stays empty, so
the line is `File: \\n` (7 bytes). The charge is that line's capacity on
an empty Rust `String`: the first `u8` allocation is 8 and then the buffer
doubles, so the empty-name line stays at 8 and the attachment line grows
to 32. `part.filename or "attachment"` would turn `""` into the fallback
and charge 32. No Rust source in this tree states the label or the charge.
"""

import json

from mash.connectors.grok_decode import _decode_message
from mash.connectors.grok_recorded import _entries


def _rust_line_capacity(canonical: str) -> int:
    """Capacity of one file line built on an empty Rust `String`.

    `push_str` of the line without its trailing newline, then `push('\\n')`.
    Alloc grows from 0 to at least 8, then doubles: 8 for `File: \\n`, 32
    for `File: attachment\\n`. No field in this tree records that charge.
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

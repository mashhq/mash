"""``serde_json_error`` against the positions serde itself reports.

Every expected ``(column, category)`` below was measured from the Rust
reader (``mash-agent-connector`` driven over malformed Copilot stores,
Dec 25, 2026): the column is serde's byte column — bytes consumed when
the error was raised — not stdlib ``json``'s position, which differs
(e.g. a bad literal: stdlib points at the token start, serde past the
mismatching byte).
"""

from __future__ import annotations

import pytest

from mash.connectors.common import serde_json_error

VALID: tuple[bytes, ...] = (
    b"{}",
    b"[1, 2]",
    b'{"a": 1e5}',
    b'"ok"',
    b"123",
    b"true",
    b" null ",
    b'{"a": "\\ud800"}',  # IgnoredAny never decodes: unpaired is fine
    b'{"a": "\\ud800\\ud800"}',
    b'{"a": "\\ud800\\udc00"}',
    b"[" * 129 + b"]" * 129,
    b"[" * 5000 + b"]" * 5000,
)

ERRORS: tuple[tuple[bytes, tuple[int, str]], ...] = (
    (b"x is not json", (1, "syntax")),
    (b"this is not json {", (2, "syntax")),
    (b'{"type": "user.message", "data": }', (34, "syntax")),
    (b'{"type": tru}', (13, "syntax")),
    (b'{"type": "user.message"', (23, "unexpected-eof")),
    (b"{bad: 1}", (2, "syntax")),
    (b'{"type" 1}', (9, "syntax")),
    (b"[1, 2,]", (7, "syntax")),
    (b'{"type": "a\\q"}', (13, "syntax")),
    (b'{"type": "a\tb"}', (11, "syntax")),
    (b"{'type': 'x'}", (2, "syntax")),
    (b'{"type": NaN}', (10, "syntax")),
    (b'{"a": 01}', (8, "syntax")),
    (b'{"a": 1.}', (9, "syntax")),
    (b'{"a": 1e}', (9, "syntax")),
    (b'{"a": 1e+}', (10, "syntax")),
    (b'{"a": -}', (8, "syntax")),
    (b'{"a": +1}', (7, "syntax")),
    (b'{"a": .5}', (7, "syntax")),
    (b'{"a": 1.x}', (9, "syntax")),
    (b'{"a": 0x10}', (8, "syntax")),
    (b'{"a": --1}', (8, "syntax")),
    (b'{"a": -', (7, "syntax")),
    (b'{"a": "\\u12"}', (13, "syntax")),
    (b'{"a": "\\u12xz"}', (13, "syntax")),
    (b'{"a": "\\', (8, "unexpected-eof")),
    (b'{"a": "abc', (10, "unexpected-eof")),
    (b'{"a": "x\\qy"}', (10, "syntax")),
    (b"{} {}", (4, "syntax")),
    (b"{}x", (3, "syntax")),
    (b"1 2", (3, "syntax")),
    (b"true false", (6, "syntax")),
    (b"{", (1, "unexpected-eof")),
    (b"[", (1, "unexpected-eof")),
    (b'{"a"', (4, "unexpected-eof")),
    (b'{"a":', (5, "unexpected-eof")),
    (b'{"a":1', (6, "unexpected-eof")),
    (b'{"a":1,', (7, "unexpected-eof")),
    (b'{"a":1,}', (8, "syntax")),
    (b"[,]", (2, "syntax")),
    (b"{,}", (2, "syntax")),
    (b"[1 2]", (4, "syntax")),
    (b'{"a"::1}', (6, "syntax")),
    (b'{"a":1 "b":2}', (8, "syntax")),
    (b"[1,", (3, "unexpected-eof")),
    (b'{"a":[1,{"b":2}', (15, "unexpected-eof")),
    (b"nul", (3, "unexpected-eof")),
    (b"nulx", (4, "syntax")),
    (b"fals", (4, "unexpected-eof")),
    (b"falsex", (6, "syntax")),
    (b"truth", (4, "syntax")),
    (b'{"a": tru', (9, "unexpected-eof")),
    (b'\x0b{"a":1}', (1, "syntax")),
    (b'\x0c{"a":1}', (1, "syntax")),
    (b'   {"a": }', (10, "syntax")),
    (b"[[[[[", (5, "unexpected-eof")),
    (b"[[[x]]]", (4, "syntax")),
    (b'{"a": "\\ux234"}', (13, "syntax")),
    (b'{"a": "\\u1x34"}', (13, "syntax")),
    (b'{"a": "\\u12x4"}', (13, "syntax")),
    (b'{"a": "\\u123x"}', (13, "syntax")),
    (b'{"a": "\\u1', (10, "unexpected-eof")),
    (b'{"a": "\\u', (9, "unexpected-eof")),
    (b'{"a": 1.', (8, "syntax")),
    (b'{"a": 1e', (8, "syntax")),
    (b'{"a": 1e+', (9, "syntax")),
    (b'{"a": 1.e5}', (9, "syntax")),
    (b"[-", (2, "syntax")),
    (b"01", (2, "syntax")),
    (b'{"a": 1e5x}', (10, "syntax")),
    (b'{"a": "b" "c"}', (11, "syntax")),
    (b"", (0, "unexpected-eof")),
)


@pytest.mark.parametrize("document", VALID)
def test_valid_documents_have_no_error(document: bytes) -> None:
    assert serde_json_error(document) is None


@pytest.mark.parametrize(("document", "expected"), ERRORS)
def test_first_error_matches_serde(document: bytes, expected: tuple[int, str]) -> None:
    assert serde_json_error(document) == expected

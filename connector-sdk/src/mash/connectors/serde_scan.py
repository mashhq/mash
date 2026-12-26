"""Serde scan layer split from common for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

import re
from typing import NoReturn

from mash.connector import RecordIssueCategory

_ESCAPES = b'"\\/bfnrt'

_HEX_DIGITS = b"0123456789abcdefABCDEF"

_STRING_SPECIAL = re.compile(rb'["\\\x00-\x1f]')

_WHITESPACE = b" \t\n\r"


class _SerdeFailure(Exception):
    """The first serde_json error in a document: byte column + category."""

    def __init__(self, column: int, category: RecordIssueCategory) -> None:
        super().__init__(column, category)
        self.column = column
        self.category = category


class _SerdeScanner:
    """A byte scanner that fails where serde_json's parser fails.

    Mirrors ``serde_json::from_str::<IgnoredAny>`` — the validity parse the
    Rust readers' diagnostics layer runs per record line — including its
    byte-consumption habits, because the recorded column is the number of
    bytes consumed when the error was raised: value dispatch and the
    structural checks consume the offending byte before failing, a bad
    escape consumes its character, ``\\u`` consumes all four hex slots
    before validating any of them, and a control byte in a string fails at
    its own index, unconsumed. Surrogate pairing is never checked
    (``IgnoredAny`` does not decode). A failure caused by running out of
    input is ``unexpected-eof`` — except inside a number, where serde
    reports a required digit at end of input as ``syntax``.
    """

    def __init__(self, data: bytes) -> None:
        self.data = data
        self.index = 0

    def fail(self, category: RecordIssueCategory) -> NoReturn:
        raise _SerdeFailure(self.index, category)

    def peek(self) -> int | None:
        if self.index < len(self.data):
            return self.data[self.index]
        return None

    def eat(self) -> int | None:
        byte = self.peek()
        if byte is not None:
            self.index += 1
        return byte

    def skip_whitespace(self) -> None:
        data = self.data
        index = self.index
        while index < len(data) and data[index] in _WHITESPACE:
            index += 1
        self.index = index

    def document(self) -> None:
        # An explicit container stack, not recursion: serde accepts
        # nesting far deeper than the interpreter's recursion limit, and a
        # pathological line must fail (or pass) the way serde does, never
        # crash the reader. States: "value" (a value begins), "key" (an
        # object key + colon), "after" (a value just completed inside the
        # innermost container — a separator is due).
        stack: list[int] = []  # 0x7B for object, 0x5B for array
        state = "value"
        while True:
            if state == "value":
                self.skip_whitespace()
                byte = self.eat()
                if byte is None:
                    self.fail("unexpected-eof")
                if byte == 0x7B or byte == 0x5B:  # { [
                    stack.append(byte)
                    self.skip_whitespace()
                    closer = 0x7D if byte == 0x7B else 0x5D  # } ]
                    if self.peek() == closer:
                        self.eat()
                        stack.pop()
                        state = "after"
                    else:
                        state = "key" if byte == 0x7B else "value"
                elif byte == 0x22:  # "
                    self.string_body()
                    state = "after"
                elif byte == 0x74:  # t
                    self.ident(b"rue")
                    state = "after"
                elif byte == 0x66:  # f
                    self.ident(b"alse")
                    state = "after"
                elif byte == 0x6E:  # n
                    self.ident(b"ull")
                    state = "after"
                elif byte == 0x2D or 0x30 <= byte <= 0x39:  # - or a digit
                    self.number(byte)
                    state = "after"
                else:
                    self.fail("syntax")
            elif state == "key":
                self.skip_whitespace()
                byte = self.eat()
                if byte is None:
                    self.fail("unexpected-eof")
                if byte != 0x22:  # "
                    self.fail("syntax")
                self.string_body()
                self.skip_whitespace()
                byte = self.eat()
                if byte is None:
                    self.fail("unexpected-eof")
                if byte != 0x3A:  # :
                    self.fail("syntax")
                state = "value"
            else:  # "after": a separator (or the document end) is due
                if not stack:
                    self.skip_whitespace()
                    if self.index < len(self.data):
                        self.eat()
                        self.fail("syntax")
                    return
                self.skip_whitespace()
                byte = self.eat()
                if byte is None:
                    self.fail("unexpected-eof")
                if byte == (0x7D if stack[-1] == 0x7B else 0x5D):
                    stack.pop()
                elif byte == 0x2C:  # ,
                    state = "key" if stack[-1] == 0x7B else "value"
                else:
                    self.fail("syntax")

    def ident(self, rest: bytes) -> None:
        for expected in rest:
            byte = self.eat()
            if byte is None:
                self.fail("unexpected-eof")
            if byte != expected:
                self.fail("syntax")

    def digit(self) -> int:
        """Consume one byte that must be a digit.

        Serde reports even the end-of-input case here as ``syntax``: its
        number parser asks for a digit and treats whatever it finds —
        including nothing — as an invalid number.
        """

        byte = self.eat()
        if byte is None or not 0x30 <= byte <= 0x39:
            self.fail("syntax")
        return byte

    def digits(self) -> None:
        data = self.data
        index = self.index
        while index < len(data) and 0x30 <= data[index] <= 0x39:
            index += 1
        self.index = index

    def number(self, first: int) -> None:
        if first == 0x2D:  # -
            first = self.digit()
        if first == 0x30:  # a leading zero stands alone
            byte = self.peek()
            if byte is not None and 0x30 <= byte <= 0x39:
                self.eat()
                self.fail("syntax")
        else:
            self.digits()
        if self.peek() == 0x2E:  # .
            self.eat()
            self.digit()
            self.digits()
        if self.peek() in (0x65, 0x45):  # e E
            self.eat()
            if self.peek() in (0x2B, 0x2D):  # + -
                self.eat()
            self.digit()
            self.digits()

    def string_body(self) -> None:
        """Scan a string whose opening quote is already consumed."""

        data = self.data
        while True:
            match = _STRING_SPECIAL.search(data, self.index)
            if match is None:
                self.index = len(data)
                self.fail("unexpected-eof")
            at = match.start()
            byte = data[at]
            if byte == 0x22:  # "
                self.index = at + 1
                return
            if byte < 0x20:
                self.index = at
                self.fail("syntax")
            # A backslash: the escape character is consumed, then judged.
            self.index = at + 1
            escape = self.eat()
            if escape is None:
                self.fail("unexpected-eof")
            if escape == 0x75:  # u
                self.unicode_escape()
            elif escape not in _ESCAPES:
                self.fail("syntax")

    def unicode_escape(self) -> None:
        valid = True
        for _ in range(4):
            byte = self.eat()
            if byte is None:
                self.fail("unexpected-eof")
            if byte not in _HEX_DIGITS:
                valid = False
        if not valid:
            self.fail("syntax")


def serde_json_error(data: bytes) -> tuple[int, RecordIssueCategory] | None:
    """The first error ``serde_json`` reports for a document, if any.

    Returns ``(column, category)`` — serde's byte column (the bytes
    consumed when the error was raised) and its category (``"syntax"`` or
    ``"unexpected-eof"``) — or ``None`` for a valid document. This is the
    position the Rust readers record in ``RecordIssue::json``; stdlib
    ``json`` points its errors at different bytes and has no eof category,
    so the Python readers cannot reuse its positions.
    """

    scanner = _SerdeScanner(data)
    try:
        scanner.document()
    except _SerdeFailure as failure:
        return failure.column, failure.category
    return None

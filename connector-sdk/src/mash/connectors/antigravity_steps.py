"""Antigravity steps layer split from antigravity for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

from typing import Any

from .antigravity_proto import (
    _WIRE_LENGTH,
    _WIRE_VARINT,
    _as_i32,
    _enum,
    _FieldBudget,
    _Fields,
    _inspect,
    _int32,
    _invalid,
    _message,
    _parse_fields,
    _string,
    _uint32,
)

_LAYOUTS: dict[
    int, tuple[int, tuple[_Path, ...], tuple[_Path, ...], tuple[_Path, ...]]
] = {
    132: (140, ((2, 1),), (), ()),
    8: (14, ((4,), (9,)), (), ()),
    9: (15, ((2,), (3, 1)), (), ((4,),)),
    7: (13, ((3,),), ((5,),), ()),
    25: (34, ((11,), (14,)), ((8,),), ()),
    47: (58, ((7,), (9,)), (), ()),
    21: (28, ((21, 1), (21, 2), (4,), (5,)), (), ((6,), (14,))),
    28: (37, ((9,), (12,), (3,), (4,)), (), ((5,),)),
    100: (113, ((8, 1), (8, 2)), (), ((10,), (4,))),
    65: (77, ((3,),), (), ()),
    112: (127, ((3,),), ((4,),), ((2,),)),
    57: (68, ((3,),), (), ((4,),)),
    38: (47, ((3,),), (), ((7,),)),
    51: (62, ((3, 1),), (), ()),
    52: (63, ((3, 2, 1),), (), ()),
    31: (40, ((2, 2), (2, 7)), (), ((5,),)),
    32: (41, ((4, 2),), (), ()),
    33: (42, ((5,),), (), ()),
    122: (136, ((6,),), (), ()),
    85: (97, ((2,),), (), ()),
    61: (73, ((8,), (11,)), (), ((4,),)),
    67: (79, ((2, 2),), (), ()),
    68: (80, ((3,),), (), ()),
    66: (78, ((3, 1, 3),), (), ()),
    123: (137, ((5,),), (), ()),
    124: (138, ((4,),), (), ()),
    56: (67, ((9,),), (), ((3,),)),
    64: (76, ((8,),), (), ((4,),)),
    79: (91, ((7,),), (), ((4,),)),
    96: (109, ((7,),), (), ((4,),)),
    74: (86, ((7,),), (), ()),
    75: (87, ((7,),), (), ()),
    76: (88, ((7,),), (), ()),
    77: (89, ((5,),), (), ()),
    78: (90, ((5,),), (), ()),
    80: (92, ((4,),), (), ()),
    88: (101, ((8,),), (), ()),
    113: (125, ((7,),), (), ()),
    120: (134, ((4,),), (), ()),
    121: (135, ((4,),), (), ()),
    125: (139, ((3,),), (), ()),
    129: (144, ((3, 1),), (), ()),
    134: (150, ((3, 3, 4),), ((3, 4), (3, 3, 7)), ()),
    93: (106, ((3,),), ((1,),), ()),
    94: (107, ((2,),), ((1,),), ()),
    95: (108, ((3,),), ((2,),), ()),
    114: (126, ((2,),), ((3,),), ((1,),)),
    135: (151, ((4,),), ((1,),), ()),
    137: (153, ((5,),), ((4,),), ()),
}

type _Path = tuple[int, ...]


class _ToolCall:
    def __init__(self, fields: _Fields) -> None:
        self.id = _string(fields, 1)
        self.name = _string(fields, 2)
        self.arguments_json = _string(fields, 3)


class _Origin:
    def __init__(self, fields: _Fields) -> None:
        self.trajectory = _string(fields, 1)
        self.step = _uint32(fields, 2)
        self.cascade = _string(fields, 4)


class _StepMetadata:
    def __init__(self, fields: _Fields) -> None:
        self.created_at = _message(fields, 1)
        self.started_at = _message(fields, 32)
        self.completed_at = _message(fields, 8)
        self.generator_model = _int32(fields, 11)
        self.source = _enum(fields, 3)
        tool_call = _message(fields, 4)
        self.tool_call = _ToolCall(tool_call) if tool_call is not None else None
        origin = _message(fields, 20)
        self.origin = _Origin(origin) if origin is not None else None
        self.requested: tuple[str, int] | None = None
        requested = _message(fields, 13)
        if requested is not None:
            # A oneof: the last variant occurrence in wire order wins.
            for tag, wire, value in requested:
                if wire == _WIRE_VARINT and tag in (1, 2):
                    assert isinstance(value, int)
                    kind = "model" if tag == 1 else "alias"
                    self.requested = (kind, _as_i32(value))
        info = _message(fields, 24)
        self.model_name: str | None = None
        self.chat_model_name: str | None = None
        if info is not None:
            self.model_name = _string(info, 8)
            self.chat_model_name = _string(info, 12)


class _Step:
    def __init__(self, fields: _Fields) -> None:
        self.kind = _enum(fields, 1)
        self.status = _enum(fields, 4)
        metadata = _message(fields, 5)
        self.metadata = _StepMetadata(metadata) if metadata is not None else None
        self.user = _message(fields, 19)
        self.assistant = _message(fields, 20)


def _wire_step(
    payload: bytes, sql_metadata: bytes | None, budget: _FieldBudget
) -> _Step:
    _inspect(payload, "step", budget)
    fields = _parse_fields(payload)
    singles: set[int] = set()
    embedded: bytes | None = None
    for tag, wire, value in fields:
        if tag in (1, 4, 5, 19, 20, 140):
            if tag in singles:
                raise _invalid("duplicate native step field")
            singles.add(tag)
        if tag == 5:
            if wire != _WIRE_LENGTH or not isinstance(value, bytes):
                raise _invalid("invalid metadata length")
            embedded = value
    if embedded != sql_metadata:
        raise _invalid("SQL and protobuf metadata disagree")
    return _Step(fields)


def _walk(data: bytes, path: _Path, visit: Any) -> None:
    """Visit every value at `path` under `data`, in stored order."""

    if not path:
        return
    field, rest = path[0], path[1:]
    for tag, wire, value in _parse_fields(data):
        if tag != field:
            continue
        if wire == _WIRE_LENGTH and isinstance(value, bytes):
            if not rest:
                visit(value)
            else:
                _walk(value, rest, visit)
        elif wire == _WIRE_VARINT and not rest:
            visit(value)


def _single(data: bytes, field: int) -> bytes | None:
    found: list[bytes] = []

    def visit(value: Any) -> None:
        if isinstance(value, bytes):
            if found:
                raise _invalid("duplicate native step field")
            found.append(value)

    _walk(data, (field,), visit)
    return found[0] if found else None


def _collect_text(lines: list[str], budget: _FieldBudget) -> Any:
    def visit(value: Any) -> None:
        if isinstance(value, bytes):
            budget.spend()
            try:
                lines.append(value.decode("utf-8"))
            except UnicodeDecodeError as error:
                raise _invalid("invalid tool result text") from error

    return visit


def _first_text(
    data: bytes, candidates: tuple[_Path, ...], budget: _FieldBudget
) -> str | None:
    for path in candidates:
        lines: list[str] = []
        _walk(data, path, _collect_text(lines, budget))
        text = "\n".join(lines)
        if text.strip():
            return text
    return None


def _flagged(data: bytes, flags: tuple[_Path, ...]) -> bool:
    found = False
    for path in flags:

        def visit(value: Any) -> None:
            nonlocal found
            if isinstance(value, int) and value != 0:
                found = True

        _walk(data, path, visit)
    return found


class _Outcome:
    def __init__(self, text: str, failed: bool) -> None:
        self.text = text
        self.failed = failed


def _outcome(kind: int, payload: bytes, budget: _FieldBudget) -> _Outcome | None:
    layout = _LAYOUTS.get(kind)
    if layout is None:
        return None
    body_field, text_paths, error_paths, failed_paths = layout
    body = _single(payload, body_field) or b""
    error = _first_text(body, error_paths, budget)
    failed = error is not None or _flagged(body, failed_paths)
    text = _first_text(body, text_paths, budget) or error
    if text is None:
        details = _single(payload, 31)
        text = (
            _first_text(details, ((9,), (1,), (2,)), budget)
            if details is not None
            else None
        ) or ""
    return _Outcome(text, failed)


class _Root:
    def __init__(self, trajectory: str, cascade: str, kind: int, source: int) -> None:
        self.trajectory = trajectory
        self.cascade = cascade
        self.kind = kind
        self.source = source

"""Antigravity proto layer split from antigravity for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

from mash.connectors.common import (
    proto_timestamp_ms,
)

FIELD_BUDGET = 65_536

type _Field = tuple[int, int, int | bytes]

type _Fields = list[_Field]

_NESTED: dict[tuple[str, int], str] = {
    ("step", 5): "step-metadata",
    ("step", 19): "user",
    ("step", 20): "assistant",
    ("assistant", 7): "leaf",
    ("user", 3): "item",
    ("item", 2): "scope",
    ("scope", 11): "leaf",
    ("metadata", 1): "leaf",
    ("metadata", 2): "leaf",
    ("metadata", 8): "leaf",
}

_WIRE_FIXED32 = 5

_WIRE_FIXED64 = 1

_WIRE_GROUP_END = 4

_WIRE_GROUP_START = 3

_WIRE_LENGTH = 2

_WIRE_VARINT = 0


class _HardError(Exception):
    """A parse failure the Rust reader reports as `failed/read_failed`."""


def _invalid(message: str) -> _HardError:
    return _HardError(f"Antigravity: {message}")


class _Unsupported(Exception):
    """A snapshot this reader cannot decode; it rejects only its own source."""


def _varint(data: bytes, index: int) -> tuple[int, int]:
    result = 0
    shift = 0
    while True:
        if index >= len(data) or shift >= 70:
            raise _invalid("invalid protobuf varint")
        byte = data[index]
        index += 1
        result |= (byte & 0x7F) << shift
        if not byte & 0x80:
            return result, index
        shift += 7
        if shift >= 70:
            raise _invalid("invalid protobuf varint")


def _skip(data: bytes, index: int, wire: int) -> int:
    """Skip one field value, prost `skip_field` semantics (groups included)."""

    if wire == _WIRE_VARINT:
        _, index = _varint(data, index)
        return index
    if wire == _WIRE_FIXED64:
        end = index + 8
    elif wire == _WIRE_FIXED32:
        end = index + 4
    elif wire == _WIRE_LENGTH:
        size, index = _varint(data, index)
        end = index + size
    elif wire == _WIRE_GROUP_START:
        while True:
            if index >= len(data):
                raise _invalid("truncated protobuf group")
            key, index = _varint(data, index)
            tag, inner_wire = key >> 3, key & 7
            if tag == 0 or inner_wire > 5:
                raise _invalid("invalid protobuf key")
            if inner_wire == _WIRE_GROUP_END:
                return index
            index = _skip(data, index, inner_wire)
    else:
        raise _invalid("invalid protobuf wire type")
    if end > len(data):
        raise _invalid("truncated protobuf field")
    return end


def _parse_fields(data: bytes) -> _Fields:
    fields: _Fields = []
    index = 0
    while index < len(data):
        key, index = _varint(data, index)
        tag, wire = key >> 3, key & 7
        if tag == 0 or wire > 5 or wire == _WIRE_GROUP_END:
            raise _invalid("invalid protobuf key")
        if wire == _WIRE_VARINT:
            value, index = _varint(data, index)
            fields.append((tag, wire, value))
        elif wire == _WIRE_LENGTH:
            size, index = _varint(data, index)
            end = index + size
            if end > len(data):
                raise _invalid("truncated protobuf message")
            fields.append((tag, wire, data[index:end]))
            index = end
        elif wire in (_WIRE_FIXED64, _WIRE_FIXED32):
            size = 8 if wire == _WIRE_FIXED64 else 4
            end = index + size
            if end > len(data):
                raise _invalid("truncated protobuf field")
            fields.append((tag, wire, int.from_bytes(data[index:end], "little")))
            index = end
        else:  # a group: capture its raw span by skipping it
            end = _skip(data, index, wire)
            fields.append((tag, wire, data[index:end]))
            index = end
    return fields


def _occurrences(fields: _Fields, tag: int, wire: int) -> list[int | bytes]:
    return [value for found, kind, value in fields if found == tag and kind == wire]


def _last(fields: _Fields, tag: int, wire: int) -> int | bytes | None:
    values = _occurrences(fields, tag, wire)
    if not values:
        # A field present with the wrong wire type is a decode error in
        # prost, not an absent field.
        if any(found == tag for found, _, _ in fields):
            raise _invalid("invalid native message wire type")
        return None
    return values[-1]


def _as_i64(value: int) -> int:
    value &= (1 << 64) - 1
    return value - (1 << 64) if value >= 1 << 63 else value


def _as_i32(value: int) -> int:
    value &= (1 << 32) - 1
    return value - (1 << 32) if value >= 1 << 31 else value


def _enum(fields: _Fields, tag: int) -> int:
    """An enumeration field as prost stores it: the raw i32.

    Unknown values are NOT a decode error (the Rust Step carries them and
    `Kind::try_from` simply does not match), so no validity check applies.
    """

    value = _last(fields, tag, _WIRE_VARINT)
    if value is None:
        return 0
    assert isinstance(value, int)
    return _as_i32(value)


def _int32(fields: _Fields, tag: int) -> int:
    value = _last(fields, tag, _WIRE_VARINT)
    if value is None:
        return 0
    assert isinstance(value, int)
    return _as_i32(value)


def _uint32(fields: _Fields, tag: int) -> int:
    value = _last(fields, tag, _WIRE_VARINT)
    if value is None:
        return 0
    assert isinstance(value, int)
    return value & (1 << 32) - 1


def _string(fields: _Fields, tag: int) -> str:
    value = _last(fields, tag, _WIRE_LENGTH)
    if value is None:
        return ""
    assert isinstance(value, bytes)
    try:
        return value.decode("utf-8")
    except UnicodeDecodeError as error:
        raise _invalid("invalid native string") from error


def _strings(fields: _Fields, tag: int) -> list[str]:
    out: list[str] = []
    for value in _occurrences(fields, tag, _WIRE_LENGTH):
        assert isinstance(value, bytes)
        try:
            out.append(value.decode("utf-8"))
        except UnicodeDecodeError as error:
            raise _invalid("invalid native string") from error
    if len(out) != sum(1 for found, _, _ in fields if found == tag):
        raise _invalid("invalid native message wire type")
    return out


def _message(fields: _Fields, tag: int) -> _Fields | None:
    """A singular message field, merged across occurrences; None if absent."""

    values = _occurrences(fields, tag, _WIRE_LENGTH)
    if not values:
        if any(found == tag for found, _, _ in fields):
            raise _invalid("invalid native message wire type")
        return None
    merged = b"".join(value for value in values if isinstance(value, bytes))
    return _parse_fields(merged)


def _messages(fields: _Fields, tag: int) -> list[_Fields]:
    out: list[_Fields] = []
    for value in _occurrences(fields, tag, _WIRE_LENGTH):
        assert isinstance(value, bytes)
        out.append(_parse_fields(value))
    if len(out) != sum(1 for found, _, _ in fields if found == tag):
        raise _invalid("invalid native message wire type")
    return out


class _FieldBudget:
    def __init__(self) -> None:
        self.remaining = FIELD_BUDGET

    def spend(self, count: int = 1) -> None:
        self.remaining -= count
        if self.remaining < 0:
            raise _invalid("protobuf field limit exceeded")


def _inspect(data: bytes, shape: str, budget: _FieldBudget) -> None:
    index = 0
    while index < len(data):
        key, index = _varint(data, index)
        tag, wire = key >> 3, key & 7
        if tag == 0 or wire > 5 or wire == _WIRE_GROUP_END:
            raise _invalid("invalid protobuf key")
        # An assistant's scalar fields allocate nothing per occurrence;
        # only its repeated tool calls count against the limit.
        if shape != "assistant" or tag == 7:
            budget.spend()
        nested = _NESTED.get((shape, tag))
        if nested is not None:
            if wire != _WIRE_LENGTH:
                raise _invalid("invalid native message wire type")
            size, index = _varint(data, index)
            end = index + size
            if end > len(data):
                raise _invalid("truncated protobuf message")
            _inspect(data[index:end], nested, budget)
            index = end
        else:
            index = _skip(data, index, wire)


def _timestamp(fields: _Fields | None) -> int | None:
    """`native::timestamp`: validated protobuf time to epoch milliseconds."""

    if fields is None:
        return None
    seconds = _last(fields, 1, _WIRE_VARINT)
    nanos = _last(fields, 2, _WIRE_VARINT)
    seconds = _as_i64(seconds) if isinstance(seconds, int) else 0
    nanos = _as_i32(nanos) if isinstance(nanos, int) else 0
    return proto_timestamp_ms(seconds, nanos)

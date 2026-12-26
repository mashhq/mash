"""Grok proto layer split from grok for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

from .grok_fields import (
    _invalid,
)

type _Field = tuple[int, int, int | bytes]

type _Fields = list[_Field]

_WIRE_FIXED32 = 5

_WIRE_FIXED64 = 1

_WIRE_GROUP_END = 4

_WIRE_GROUP_START = 3

_WIRE_LENGTH = 2

_WIRE_VARINT = 0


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
        else:
            end = _skip(data, index, wire)
            fields.append((tag, wire, data[index:end]))
            index = end
    return fields


def _inspect(data: bytes, nested: tuple[int, ...], budget: list[int]) -> None:
    """cursor/store.rs::inspect: count fields before prost allocates."""

    index = 0
    while index < len(data):
        budget[0] -= 1
        if budget[0] < 0:
            raise _invalid("protobuf field limit exceeded")
        key, index = _varint(data, index)
        tag, wire = key >> 3, key & 7
        if tag == 0 or wire > 5:
            raise _invalid("invalid protobuf key")
        if wire == _WIRE_LENGTH and tag in nested:
            size, index = _varint(data, index)
            end = index + size
            if end > len(data):
                raise _invalid("truncated protobuf field")
            _inspect(data[index:end], (), budget)
            index = end
        else:
            index = _skip(data, index, wire)


def _occurrences(fields: _Fields, tag: int, wire: int) -> list[int | bytes]:
    return [value for found, kind, value in fields if found == tag and kind == wire]


def _last(fields: _Fields, tag: int, wire: int) -> int | bytes | None:
    values = _occurrences(fields, tag, wire)
    if not values:
        if any(found == tag for found, _, _ in fields):
            raise _invalid("invalid native message wire type")
        return None
    return values[-1]


def _bytes_list(fields: _Fields, tag: int) -> list[bytes]:
    values: list[bytes] = []
    for value in _occurrences(fields, tag, _WIRE_LENGTH):
        assert isinstance(value, bytes)
        values.append(value)
    return values


def _string_last(fields: _Fields, tag: int) -> str:
    value = _last(fields, tag, _WIRE_LENGTH)
    if value is None:
        return ""
    assert isinstance(value, bytes)
    try:
        return value.decode("utf-8")
    except UnicodeDecodeError:
        raise _invalid("invalid native protobuf string") from None


def _string_opt(fields: _Fields, tag: int) -> str | None:
    value = _last(fields, tag, _WIRE_LENGTH)
    if value is None:
        return None
    assert isinstance(value, bytes)
    try:
        return value.decode("utf-8")
    except UnicodeDecodeError:
        raise _invalid("invalid native protobuf string") from None


def _u64_opt(fields: _Fields, tag: int) -> int | None:
    value = _last(fields, tag, _WIRE_VARINT)
    if value is None:
        return None
    assert isinstance(value, int)
    return value


def _bool_opt(fields: _Fields, tag: int) -> bool | None:
    value = _u64_opt(fields, tag)
    return None if value is None else value != 0


def _i32_opt(fields: _Fields, tag: int) -> int | None:
    value = _u64_opt(fields, tag)
    if value is None:
        return None
    value &= (1 << 32) - 1
    return value - (1 << 32) if value >= 1 << 31 else value


class _ProtoRoot:
    def __init__(self, fields: _Fields) -> None:
        self.messages = _bytes_list(fields, 1)
        self.turns = _bytes_list(fields, 8)
        self.workspaces = [
            self._string(value) for value in _occurrences(fields, 9, _WIRE_LENGTH)
        ]
        self.archives = _bytes_list(fields, 13)
        self.repositories: list[str] = []
        for raw in _bytes_list(fields, 21):
            self.repositories.append(_string_last(_parse_fields(raw), 1))
        self.started_at = _u64_opt(fields, 26)

    @staticmethod
    def _string(value: int | bytes) -> str:
        assert isinstance(value, bytes)
        try:
            return value.decode("utf-8")
        except UnicodeDecodeError:
            raise _invalid("invalid native protobuf string") from None


def _decode_root(data: bytes) -> _ProtoRoot:
    return _ProtoRoot(_parse_fields(data))


def _proto_timestamp(value: int | None) -> int | None:
    """evidence::timestamp: a u64 millisecond count must fit an i64."""

    if value is None:
        return None
    if value >= 1 << 63:
        raise _invalid("native timestamp exceeds milliseconds range")
    return value

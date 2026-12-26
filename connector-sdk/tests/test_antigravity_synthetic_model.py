"""`<synthetic>` is not an observed Antigravity model.

`identity` in `crates/mash-model/src/tools/execution.rs` line 62 drops
that stand-in (`*value != "<synthetic>"`). `ModelAttribution::observed`
uses it, and `crates/mash-model/src/tools/tests.rs` line 60 asserts the
result is `None`. An absent name falls through to a positive
`generator_model` (`crates/mash-ingest/src/antigravity/proto.rs` line
120), kept as `antigravity:model:N` (`docs/internal/agent-history.md`
line 50). Charging `<synthetic>` itself is the gap.
"""

from mash.connector import Message, ToolCall, ToolResult
from mash.connectors.antigravity_parts import (
    KIND_ASSISTANT,
    STATUS_DONE,
    _Metadata,
    _normalize_step,
)
from mash.connectors.antigravity_proto import _parse_fields
from mash.connectors.antigravity_steps import _Root, _Step


def _varint(value: int) -> bytes:
    out = bytearray()
    while True:
        piece = value & 0x7F
        value >>= 7
        if value:
            out.append(piece | 0x80)
        else:
            out.append(piece)
            return bytes(out)


def _length(tag: int, body: bytes) -> bytes:
    return _varint((tag << 3) | 2) + _varint(len(body)) + body


def _varint_field(tag: int, value: int) -> bytes:
    return _varint(tag << 3) + _varint(value)


def _step(*, chat: str, model: str, generator: int) -> _Step:
    info = b""
    if model:
        info += _length(8, model.encode())
    if chat:
        info += _length(12, chat.encode())
    metadata = _varint_field(11, generator) if generator else b""
    if info:
        metadata += _length(24, info)
    payload = (
        _varint_field(1, KIND_ASSISTANT)
        + _varint_field(4, STATUS_DONE)
        + _length(5, metadata)
        + _length(20, _length(1, b"hello"))
    )
    return _Step(_parse_fields(payload))


def _observed(step: _Step) -> str | None:
    messages: list[Message | ToolCall | ToolResult] = []
    _normalize_step(
        root=_Root("trajectory", "cascade", 0, 0),
        metadata=_Metadata([]),
        index=0,
        step=step,
        outcome=None,
        messages=messages,
        retained=0,
    )
    (message,) = messages
    assert isinstance(message, Message)
    return message.model


def test_synthetic_names_fall_back_to_the_generator_model() -> None:
    observed = _observed(_step(chat="<synthetic>", model="<synthetic>", generator=4))
    assert observed == "antigravity:model:4"


def test_synthetic_chat_name_does_not_hide_a_real_model_name() -> None:
    observed = _observed(_step(chat="<synthetic>", model="gemini-2.5-pro", generator=4))
    assert observed == "gemini-2.5-pro"


def test_synthetic_without_a_generator_is_not_charged_as_observed() -> None:
    assert _observed(_step(chat="<synthetic>", model="", generator=0)) is None

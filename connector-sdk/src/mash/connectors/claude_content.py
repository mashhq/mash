"""Claude content layer split from claude for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

from typing import Any

from mash.connector import (
    ToolCallActivity,
    ToolResultActivity,
)
from mash.connectors.common import (
    compact_json,
)

_ABSENT: Any = object()

_CONTEXT_KINDS = {
    "tool_use",
    "image",
    "input_image",
    "document",
    "toolCall",
    "tool_result",
    "thinking",
    "event_msg",
    "item_completed",
    "task_started",
    "task_complete",
    "attachment",
    "unknown",
    "system",
}

type _Content = tuple[str, Any]

_KINDS = {
    "user": "user",
    "assistant": "assistant",
    "system": "system",
    "text": "text",
    "response_item": "response_item",
    "event_msg": "event_msg",
    "item_completed": "item_completed",
    "task_started": "task_started",
    "task_complete": "task_complete",
    "session_meta": "session_meta",
    "turn_context": "turn_context",
    "message": "message",
    "function_call": "function_call",
    "custom_tool_call": "custom_tool_call",
    "function_call_output": "function_call_output",
    "custom_tool_call_output": "custom_tool_call_output",
    "thinking": "thinking",
    "toolCall": "toolCall",
    "tool_use": "tool_use",
    "tool_result": "tool_result",
    "input_text": "input_text",
    "output_text": "output_text",
    "image": "image",
    "input_image": "input_image",
    "document": "document",
    "attachment": "attachment",
}


class _HardError(Exception):
    """A parse failure the Rust reader reports as `failed/read_failed`."""


class _Rejected(Exception):
    """A line the Rust `Record` decode rejects (counted, not fatal)."""


class _Unprovable(Exception):
    """Ancestry the fold cannot prove; keeps the previous contribution."""


def _kind(value: Any) -> str:
    if value is _ABSENT:
        return "unknown"
    if not isinstance(value, str):
        raise _Rejected("record kind is not a string")
    return _KINDS.get(value, "unknown")


def _opt_str(record: dict[str, Any], key: str) -> str | None:
    value = record.get(key)
    if value is None:
        return None
    if not isinstance(value, str):
        raise _Rejected(f"field {key} is not a string")
    return value


def _lenient_str(record: dict[str, Any], key: str) -> str | None:
    value = record.get(key)
    return value if isinstance(value, str) else None


def _lenient_bool(record: dict[str, Any], key: str) -> bool | None:
    value = record.get(key)
    return value if type(value) is bool else None


def _req_bool(record: dict[str, Any], key: str) -> bool:
    value = record.get(key, False)
    if type(value) is not bool:
        raise _Rejected(f"field {key} is not a boolean")
    return value


def _stringify(value: Any) -> str:
    """json::stringify: a string value renders as itself, else compact JSON."""

    if isinstance(value, str):
        return value
    return compact_json(value)


class _Block:
    def __init__(self, record: dict[str, Any]) -> None:
        self.kind = _kind(record.get("type", _ABSENT))
        self.text = _opt_str(record, "text")
        self.thinking = _opt_str(record, "thinking")
        self.name = _opt_str(record, "name")
        self.id = _opt_str(record, "id")
        self.tool_use_id = _opt_str(record, "tool_use_id")
        self.title = _opt_str(record, "title")
        self.image_url = _opt_str(record, "image_url")
        is_error = record.get("is_error")
        if is_error is not None and type(is_error) is not bool:
            raise _Rejected("block is_error is not a boolean")
        self.is_error = is_error
        content = record.get("content")
        self.content = _decode_content(content) if content is not None else None
        source = record.get("source")
        if source is not None:
            self._media_source(source)
        # Opaque tool data: a present JSON null is distinct from absence.
        self.arguments = record.get("arguments", _ABSENT)
        self.input = record.get("input", _ABSENT)

    @staticmethod
    def _media_source(source: Any) -> None:
        if not isinstance(source, dict):
            raise _Rejected("media source is not an object")
        kind = source.get("type")
        if not isinstance(kind, str):
            raise _Rejected("media source type is not a string")
        if kind == "base64":
            if not isinstance(source.get("media_type"), str) or not isinstance(
                source.get("data"), str
            ):
                raise _Rejected("base64 media source is incomplete")
        elif kind == "url":
            if not isinstance(source.get("url"), str):
                raise _Rejected("url media source is incomplete")

    def flatten(self) -> str | None:
        if self.text is not None:
            return self.text
        if self.content is not None and self.content[0] == "text":
            return self.content[1]  # type: ignore[return-value]
        if self.kind in ("image", "input_image", "document"):
            default = "document" if self.kind == "document" else "image"
            return f"[Attachment: {self.title or default}]"
        if self.kind == "thinking":
            if self.thinking is None:
                return None
            return f"[Thinking] {self.thinking}"
        if self.kind in ("toolCall", "tool_use"):
            value = self.arguments if self.kind == "toolCall" else self.input
            rendered = "" if value is _ABSENT else _stringify(value)
            return f"Tool {self.name or 'unknown'}: {rendered}"
        if self.kind == "tool_result":
            if self.content is None:
                return None
            return _flatten(self.content)
        return None

    def tools(self) -> tuple[list[ToolCallActivity], list[ToolResultActivity]]:
        if self.kind == "tool_use":
            return (
                [
                    ToolCallActivity(
                        name=self.name,
                        call_id=self.id,
                        input=None if self.input is _ABSENT else self.input,
                        input_present=self.input is not _ABSENT,
                    )
                ],
                [],
            )
        if self.kind == "toolCall":
            return (
                [
                    ToolCallActivity(
                        name=self.name,
                        call_id=self.id,
                        input=None if self.arguments is _ABSENT else self.arguments,
                        input_present=self.arguments is not _ABSENT,
                    )
                ],
                [],
            )
        if self.kind == "tool_result":
            return (
                [],
                [ToolResultActivity(call_id=self.tool_use_id, is_error=self.is_error)],
            )
        return [], []


def _decode_content(value: Any) -> _Content:
    if isinstance(value, str):
        return ("text", value)
    if isinstance(value, list):
        return (
            "blocks",
            [_Block(_block_record(item)) for item in value],
        )
    if isinstance(value, dict):
        return ("block", _Block(value))
    raise _Rejected("content matches no known shape")


def _block_record(value: Any) -> dict[str, Any]:
    if not isinstance(value, dict):
        raise _Rejected("content block is not an object")
    return value


def _flatten(content: _Content) -> str | None:
    kind, value = content
    if kind == "text":
        return value
    if kind == "block":
        return value.flatten()
    parts = [part for block in value if (part := block.flatten()) is not None]
    if not parts:
        return None
    return "\n".join(parts)


def _projected(content: _Content) -> tuple[str, str | None] | None:
    flat = _flatten(content)
    if flat is None:
        return None
    kind, value = content
    if kind == "block" and value.kind in _CONTEXT_KINDS:
        return flat, ""
    if kind == "blocks" and any(block.kind in _CONTEXT_KINDS for block in value):
        projection = "\n".join(
            part
            for block in value
            if block.kind not in _CONTEXT_KINDS
            and (part := block.flatten()) is not None
        )
        return flat, projection
    return flat, None


def _content_tools(
    content: _Content,
) -> tuple[list[ToolCallActivity], list[ToolResultActivity]]:
    kind, value = content
    calls: list[ToolCallActivity] = []
    results: list[ToolResultActivity] = []
    blocks = [value] if kind == "block" else value if kind == "blocks" else []
    for block in blocks:
        block_calls, block_results = block.tools()
        calls.extend(block_calls)
        results.extend(block_results)
    return calls, results

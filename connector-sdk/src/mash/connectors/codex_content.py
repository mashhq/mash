"""Codex content layer split from codex for the 500-line file gate.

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


class _RecordError(Exception):
    """A line the Rust `Record` decode rejects (counted, not fatal)."""


def _kind(value: object) -> str:
    if value is None:
        return "unknown"
    if not isinstance(value, str):
        raise _RecordError("record kind is not a string")
    return _KINDS.get(value, "unknown")


def _opt_str(record: dict[str, Any], key: str) -> str | None:
    value = record.get(key)
    if value is None:
        return None
    if not isinstance(value, str):
        raise _RecordError(f"field {key} is not a string")
    return value


def _stringify(value: Any) -> str:
    """json::stringify: a string value renders as itself, else compact JSON."""

    if isinstance(value, str):
        return value
    return compact_json(value)


class _Block:
    def __init__(self, raw: object) -> None:
        record = raw if isinstance(raw, dict) else None
        if record is None:
            raise _RecordError("content block is not an object")
        self.kind = _kind(record.get("type"))
        self.text = _opt_str(record, "text")
        content = record.get("content")
        self.content = _decode_content(content) if content is not None else None
        self.thinking = _opt_str(record, "thinking")
        self.name = _opt_str(record, "name")
        self.id = _opt_str(record, "id")
        self.tool_use_id = _opt_str(record, "tool_use_id")
        is_error = record.get("is_error")
        if is_error is not None and type(is_error) is not bool:
            raise _RecordError("block is_error is not a boolean")
        self.is_error = is_error
        self.arguments = record.get("arguments", _ABSENT)
        self.input = record.get("input", _ABSENT)
        self.title = _opt_str(record, "title")
        self.image_url = _opt_str(record, "image_url")
        source = record.get("source")
        if source is not None:
            _decode_media_source(source)

    def flatten(self) -> str | None:
        text = self.text
        if text is None and self.content is not None and self.content[0] == "text":
            text = self.content[1]
        if text is not None:
            return text
        if self.kind in ("image", "input_image", "document"):
            name = self.title or ("document" if self.kind == "document" else "image")
            return f"[Attachment: {name}]"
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
            return _flatten_content(self.content)
        return None

    def tools(self) -> tuple[list[ToolCallActivity], list[ToolResultActivity]]:
        if self.kind == "tool_use":
            return (
                [
                    ToolCallActivity(
                        name=self.name,
                        call_id=self.id,
                        input=None if self.input is _ABSENT else self.input,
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


def _decode_media_source(raw: object) -> None:
    record = raw if isinstance(raw, dict) else None
    if record is None:
        raise _RecordError("media source is not an object")
    kind = record.get("type")
    if not isinstance(kind, str):
        raise _RecordError("media source has no type")
    if kind == "base64":
        _opt_str(record, "media_type")
        if not isinstance(record.get("media_type"), str) or not isinstance(
            record.get("data"), str
        ):
            raise _RecordError("invalid base64 media source")
    elif kind == "url":
        if not isinstance(record.get("url"), str):
            raise _RecordError("invalid url media source")


def _decode_content(raw: object) -> tuple[str, Any]:
    if isinstance(raw, str):
        return ("text", raw)
    if isinstance(raw, list):
        return ("blocks", [_Block(item) for item in raw])
    if isinstance(raw, dict):
        return ("block", _Block(raw))
    raise _RecordError("content has an unknown shape")


def _flatten_content(content: tuple[str, Any]) -> str | None:
    kind, value = content
    if kind == "text":
        return str(value)
    if kind == "block":
        return value.flatten()
    parts = []
    for block in value:
        flat = block.flatten()
        if flat is not None:
            parts.append(flat)
    if not parts:
        return None
    return "\n".join(parts)


def _projected_content(
    content: tuple[str, Any],
) -> tuple[str, str | None] | None:
    flat = _flatten_content(content)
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
            for part in [block.flatten()]
            if part is not None
        )
        return flat, projection
    return flat, None


def _content_tools(
    content: tuple[str, Any],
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

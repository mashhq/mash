"""Codex store normalize layer split from codex_store for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

import json
import os
from pathlib import Path
from typing import Any, cast
from urllib.parse import unquote, urlsplit

from mash.connector import (
    Execution,
    Role,
    ToolCallActivity,
    ToolResultActivity,
)

from .codex_store_fields import (
    _ABSENT,
    _dump_struct,
    _invalid,
    _opt_int,
    _opt_str,
    _Raw,
    _req_dict,
    _req_int,
    _req_str,
    _str_list,
)

MAX_FILES = 32

_ROLES = {"user", "assistant", "system", "developer", "tool"}

_TOOL_KINDS = {
    "commandExecution",
    "fileChange",
    "mcpToolCall",
    "dynamicToolCall",
    "collabAgentToolCall",
    "webSearch",
    "imageGeneration",
}


def _folder(cwd: str) -> str:
    if cwd.startswith("\\\\?\\UNC\\"):
        return "\\\\" + cwd[len("\\\\?\\UNC\\") :]
    if cwd.startswith("\\\\?\\"):
        return cwd[len("\\\\?\\") :]
    return cwd


def _state_path(path: Path) -> Path:
    return path.with_name("state_5.sqlite")


class _Text:
    def __init__(self, canonical: str, dialogue: str, role: Role) -> None:
        self.canonical = canonical
        self.dialogue = dialogue
        self.role = role
        self.attachments = 0
        # ``Source::retained_size`` at parse time. Rust's message builder
        # charges this and spills past 16 MiB; the connector frame must not
        # inline it (six exact 4 MiB data URLs are 16 B over the 32 MiB frame).
        self.attachment_retained = 0
        self.call: ToolCallActivity | None = None
        self.result: ToolResultActivity | None = None


def _exact(text: str) -> int:
    """``String::from(&str)`` capacity, which is the byte length."""

    return len(text.encode())


def _data_url(url: str) -> tuple[str, str] | None:
    """``url.strip_prefix("data:").and_then(|s| s.split_once(";base64,"))``."""

    if not url.startswith("data:"):
        return None
    media, separator, data = url[len("data:") :].partition(";base64,")
    if not separator:
        return None
    return media, data


def _file_url_path(url: str) -> str | None:
    parts = urlsplit(url)
    if parts.scheme != "file" or parts.netloc not in ("", "localhost"):
        return None
    return unquote(parts.path)


def _url_retained(name: str, url: str) -> int:
    """``attachments::url`` then ``Source::retained_size``."""

    embedded = _data_url(url)
    if embedded is not None:
        media, data = embedded
        return _exact(name) + _exact(media) + _exact(data)
    path = _file_url_path(url)
    if path is not None:
        return _exact(name) + _exact("application/octet-stream") + _exact(path)
    return _exact(name) + _exact("application/octet-stream")


def _local_image_retained(path: str) -> int:
    """``attachments::local_image`` then ``Source::retained_size``.

    The path contributes its byte length, not its file size. A 4 MiB file
    is still only the path until retention, which this reader does not do.
    """

    filename = Path(path).name
    name = filename if filename else "image"
    media = {
        ".png": "image/png",
        ".jpg": "image/jpeg",
        ".jpeg": "image/jpeg",
        ".gif": "image/gif",
        ".webp": "image/webp",
    }.get(Path(path).suffix.lower(), "application/octet-stream")
    return _exact(name) + _exact(media) + len(os.fsencode(path))


def _provider_execution(status: str | None, duration: int | None) -> Execution | None:
    duration_ms = duration if duration is not None and duration >= 0 else None
    if status is None and duration_ms is None:
        return None
    return Execution(
        status=status,
        duration_ms=duration_ms,
        duration_source="provider" if duration_ms is not None else None,
    )


class _ToolPayload:
    def __init__(self, record: dict[str, Any]) -> None:
        self.duration_ms = _opt_int(record, "durationMs", "tool item")
        self.status = _opt_str(record, "status", "tool item")
        self.tool = _opt_str(record, "tool", "tool item")
        self.name = _opt_str(record, "name", "tool item")
        self.arguments = record.get("arguments")
        # "id" is the Item's own field, captured before the flattened body
        # is decoded, so it never reaches the payload's context map.
        consumed = {"id", "type", "durationMs", "status", "tool", "name", "arguments"}
        self.context = {
            key: value for key, value in record.items() if key not in consumed
        }

    def tool_name(self, kind: str) -> str:
        if self.tool is not None:
            return self.tool
        if self.name is not None:
            return self.name
        return kind

    def execution(self) -> Execution | None:
        return _provider_execution(self.status, self.duration_ms)

    def canonical(self, kind: str) -> str:
        pairs: list[tuple[str, Any]] = [("type", kind)]
        if self.duration_ms is not None:
            pairs.append(("durationMs", self.duration_ms))
        if self.status is not None:
            pairs.append(("status", self.status))
        if self.tool is not None:
            pairs.append(("tool", self.tool))
        if self.name is not None:
            pairs.append(("name", self.name))
        if self.arguments is not None:
            pairs.append(("arguments", self.arguments))
        for key in sorted(self.context):
            pairs.append((key, self.context[key]))
        return _dump_struct(pairs)


def _input(record: Any) -> tuple[str, dict[str, Any]]:
    record = _req_dict(record, "user input")
    kind = record.get("type")
    if kind == "text":
        _req_str(record, "text", "text input")
    elif kind == "image":
        _opt_str(record, "url", "image input")
        _opt_str(record, "fileId", "image input")
    elif kind == "localImage":
        _req_str(record, "path", "localImage input")
    elif kind == "audio":
        _req_str(record, "url", "audio input")
    elif kind == "localAudio":
        _req_str(record, "path", "localAudio input")
    elif kind in ("skill", "mention"):
        _req_str(record, "name", f"{kind} input")
        _req_str(record, "path", f"{kind} input")
    else:
        raise _invalid("unknown user input type")
    return kind, record  # type: ignore[return-value]


def _user_text(text: _Text, content: Any) -> None:
    if not isinstance(content, list):
        raise _invalid("userMessage content is not a list")
    text.role = "user"
    canonical: list[str] = []
    dialogue: list[str] = []
    for raw in content:
        kind, record = _input(raw)
        if kind == "text":
            canonical.append(record["text"])
            dialogue.append(record["text"])
        elif kind == "image":
            url = record.get("url")
            file_id = record.get("fileId")
            if url is None and file_id is None:
                raise _invalid("image input has no URL or file identity")
            if isinstance(url, str):
                text.attachment_retained += _url_retained("image", url)
            elif isinstance(file_id, str):
                text.attachment_retained += _exact(f"image {file_id}") + _exact(
                    "application/octet-stream"
                )
            text.attachments += 1
            canonical.append("[Image]")
        elif kind == "localImage":
            text.attachment_retained += _local_image_retained(record["path"])
            text.attachments += 1
            canonical.append(f"[Image: {record['path']}]")
        elif kind == "audio":
            text.attachment_retained += _url_retained("audio", record["url"])
            text.attachments += 1
            canonical.append("[Audio]")
        elif kind == "localAudio":
            text.attachment_retained += (
                _exact("audio")
                + _exact("application/octet-stream")
                + len(os.fsencode(record["path"]))
            )
            text.attachments += 1
            canonical.append(f"[Audio: {record['path']}]")
        else:
            canonical.append(f"{record['name']}: {record['path']}")
    text.canonical = "\n".join(canonical)
    text.dialogue = "\n".join(dialogue)


def _normalize_item(record: dict[str, Any]) -> _Text | None:
    item_id = _req_str(record, "id", "item")
    kind = record.get("type")
    if not isinstance(kind, str):
        raise _invalid("item type is not a string")
    if kind in _TOOL_KINDS:
        payload = _ToolPayload(record)
        text = _Text(payload.canonical(kind), "", "assistant")
        text.call = ToolCallActivity(
            name=payload.tool_name(kind),
            call_id=item_id,
            input=payload.arguments,
            execution=payload.execution(),
        )
        return text
    if kind == "userMessage":
        content = record.get("content", _ABSENT)
        if content is _ABSENT:
            raise _invalid("userMessage has no content")
        text = _Text("", "", "assistant")
        _user_text(text, content)
    elif kind == "agentMessage":
        message = _req_str(record, "text", "agentMessage")
        if not message.strip():
            return None
        text = _Text(message, message, "assistant")
    elif kind == "hookPrompt":
        fragments = record.get("fragments", _ABSENT)
        if not isinstance(fragments, list):
            raise _invalid("hookPrompt fragments are not a list")
        texts = [
            _req_str(_req_dict(fragment, "hook fragment"), "text", "hook fragment")
            for fragment in fragments
        ]
        text = _Text("\n".join(texts), "", "developer")
    elif kind == "plan":
        text = _Text(
            _dump_struct(
                [("type", "plan"), ("text", _req_str(record, "text", "plan"))]
            ),
            "",
            "assistant",
        )
    elif kind == "reasoning":
        summary = _str_list(record, "summary", "reasoning")
        content = _str_list(record, "content", "reasoning")
        thinking = "\n".join(part for part in [*summary, *content] if part.strip())
        if not thinking:
            return None
        text = _Text(f"[Thinking] {thinking}", "", "assistant")
    elif kind == "functionCallOutput":
        payload = _ToolPayload(record)
        text = _Text(payload.canonical(kind), "", "tool")
        text.result = ToolResultActivity(call_id=item_id, execution=payload.execution())
    elif kind == "imageView":
        path = _req_str(record, "path", "imageView")
        text = _Text(
            _dump_struct([("type", "imageView"), ("path", path)]), "", "assistant"
        )
        text.attachment_retained += _local_image_retained(path)
        text.attachments += 1
    elif kind == "sleep":
        duration = _req_int(record, "durationMs", "sleep")
        text = _Text(
            _dump_struct([("type", "sleep"), ("durationMs", duration)]),
            "",
            "assistant",
        )
    elif kind == "subAgentActivity":
        text = _Text(
            _dump_struct(
                [
                    ("type", "subAgentActivity"),
                    (
                        "agentThreadId",
                        _req_str(record, "agentThreadId", "subAgentActivity"),
                    ),
                    ("agentPath", _req_str(record, "agentPath", "subAgentActivity")),
                    ("kind", _req_str(record, "kind", "subAgentActivity")),
                ]
            ),
            "",
            "assistant",
        )
    elif kind in ("enteredReviewMode", "exitedReviewMode"):
        text = _Text(
            _dump_struct(
                [("type", kind), ("review", _req_str(record, "review", kind))]
            ),
            "",
            "assistant",
        )
    elif kind == "contextCompaction":
        text = _Text(_dump_struct([("type", "contextCompaction")]), "", "assistant")
    else:
        raise _invalid(f"unknown item type {kind!r}")
    if text.attachments > MAX_FILES:
        raise _invalid("too many item attachments")
    return text


def _presentation(value: Any) -> str:
    if value in ("WholeItem", "InlineMarkdown"):
        return json.dumps(value)
    record = _req_dict(value, "presentation")
    if set(record) == {"InlineVisualization"}:
        inner = _req_dict(record["InlineVisualization"], "presentation")
        index = _req_int(inner, "index", "presentation")
        return _dump_struct(
            [("InlineVisualization", _Raw(_dump_struct([("index", index)])))]
        )
    raise _invalid("unknown presentation")


def _normalize_realtime(record: dict[str, Any]) -> _Text:
    _req_str(record, "id", "realtime item")
    kind = record.get("type")
    if kind == "transcript_segment":
        _req_str(record, "realtime_session_id", "realtime item")
        role = _req_str(record, "role", "realtime item")
        if role not in _ROLES:
            raise _invalid("realtime role is outside the SDK roles")
        text = _req_str(record, "text", "realtime item")
        return _Text(text, text, cast("Role", role))
    if kind == "realtime_session_started":
        canonical = _dump_struct(
            [
                ("type", kind),
                (
                    "realtime_session_id",
                    _req_str(record, "realtime_session_id", "realtime item"),
                ),
            ]
        )
    elif kind == "realtime_session_closed":
        canonical = _dump_struct(
            [
                ("type", kind),
                (
                    "realtime_session_id",
                    _req_str(record, "realtime_session_id", "realtime item"),
                ),
                ("outcome", _req_str(record, "outcome", "realtime item")),
            ]
        )
    elif kind == "bem_item_promoted":
        canonical = _dump_struct(
            [
                ("type", kind),
                (
                    "realtime_session_id",
                    _req_str(record, "realtime_session_id", "realtime item"),
                ),
                ("turn_id", _req_str(record, "turn_id", "realtime item")),
                ("item_id", _req_str(record, "item_id", "realtime item")),
                (
                    "presentation",
                    _Raw(_presentation(record.get("presentation", _ABSENT))),
                ),
            ]
        )
    else:
        raise _invalid(f"unknown realtime item type {kind!r}")
    return _Text(canonical, "", "system")

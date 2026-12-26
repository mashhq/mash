"""Grok decode layer split from grok for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

from typing import Any, cast

from mash.connector import (
    Role,
)
from mash.connectors import dialogue

from .grok_fields import (
    _ABSENT,
    _def_bool,
    _invalid,
    _is_drive_path,
    _opt_bool,
    _opt_str,
    _parse_json,
    _req_dict,
    _req_str,
)

_CONTEXT_TAGS: tuple[str, ...] = (
    "user_info",
    "project_layout",
    "rules",
    "always_applied_workspace_rules",
    "agent_requestable_workspace_rules",
    "user_rules",
    "agent_skills",
    "available_skills",
    "cloud_instructions",
    "cloud_task_instructions",
    "open_and_recently_viewed_files",
    "system_reminder",
    "system-reminder",
    "instructions_update",
    "mcp_instructions",
    "mcp_file_system",
    "mcp_file_system_servers",
    "git_status",
    "agent_transcripts",
    "cursor_rules_context",
    "attached_files",
    "system_notification",
    "task_notification",
    "agent_notification",
)

_ROLES = {"user", "assistant", "system", "developer", "tool"}


class _Part:
    def __init__(self, kind: str, **fields: Any) -> None:
        self.kind = kind
        self.__dict__.update(fields)


class _NativeMessage:
    def __init__(self, role: Role, content: Any, summary: bool) -> None:
        self.role = role
        # content: a str, or a list[_Part]
        self.content = content
        self.is_summary = summary


def _decode_part(raw: Any) -> _Part:
    record = _req_dict(raw, "message part")
    kind = record.get("type")
    if not isinstance(kind, str):
        raise _invalid("message part type is not a string")
    if kind == "text":
        return _Part("text", text=_req_str(record, "text", "text part"))
    if kind == "reasoning":
        return _Part("reasoning", text=_req_str(record, "text", "reasoning part"))
    if kind == "redacted-reasoning":
        return _Part("redacted")
    if kind == "tool-call":
        if "args" not in record:
            raise _invalid("tool-call part has no args")
        return _Part(
            "tool-call",
            tool_call_id=_opt_str(record, "toolCallId", "tool-call part"),
            tool_name=_req_str(record, "toolName", "tool-call part"),
            args=record["args"],
        )
    if kind == "tool-result":
        return _Part(
            "tool-result",
            tool_call_id=_opt_str(record, "toolCallId", "tool-result part"),
            tool_name=_req_str(record, "toolName", "tool-result part"),
            result=record.get("result"),
            is_error=_opt_bool(record, "isError", "tool-result part"),
        )
    if kind == "file":
        return _Part("file", filename=_opt_str(record, "filename", "file part"))
    if kind == "image":
        return _Part("image")
    return _Part("unknown")


def _decode_message(data: bytes) -> _NativeMessage:
    record = _req_dict(_parse_json(data), "native message")
    role = record.get("role")
    if not isinstance(role, str):
        raise _invalid("native message role is not a string")
    if role not in _ROLES:
        raise _invalid(f"native message role {role!r} is outside the SDK roles")
    content = record.get("content", _ABSENT)
    if isinstance(content, str):
        decoded: Any = content
    elif isinstance(content, list):
        decoded = [_decode_part(part) for part in content]
    else:
        raise _invalid("native message content is neither text nor parts")
    summary = False
    options = record.get("providerOptions")
    if options is not None:
        options = _req_dict(options, "providerOptions")
        cursor = options.get("cursor")
        if cursor is not None:
            cursor = _req_dict(cursor, "providerOptions.cursor")
            summary = _def_bool(cursor, "isSummary", "providerOptions.cursor")
    return _NativeMessage(cast("Role", role), decoded, summary)


def _projection(role: str, text: str) -> str:
    clean = dialogue.without_context_blocks(text, _CONTEXT_TAGS)
    clean = dialogue.without_context_blocks(clean, ("think", "thinking"))
    return dialogue.visible(role, clean).strip()


def _first_text(message: _NativeMessage) -> str | None:
    if isinstance(message.content, str):
        return message.content
    for part in message.content:
        if part.kind == "text":
            return part.text
    return None


def _working_directory(message: _NativeMessage) -> str | None:
    text = _first_text(message)
    if text is None:
        return None
    _, found, rest = text.partition("<user_info>")
    if not found:
        return None
    block, found, _ = rest.partition("</user_info>")
    if not found:
        return None
    for line in block.splitlines():
        line = line.strip()
        for prefix in ("Current working directory:", "Workspace Path:"):
            if line.startswith(prefix):
                path = line[len(prefix) :].strip()
                if path.startswith("/") or _is_drive_path(path):
                    return path
                break
    return None


def _spoken(message: _NativeMessage) -> str:
    if isinstance(message.content, str):
        text = message.content
    else:
        text = "".join(part.text for part in message.content if part.kind == "text")
    return _projection(message.role, text)

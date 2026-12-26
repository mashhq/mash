"""Antigravity parts layer split from antigravity for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

import json
import unicodedata
from typing import Any, Protocol

from mash.connector import (
    Execution,
    Message,
    Role,
    ToolCall,
    ToolCallActivity,
    ToolResult,
    ToolResultActivity,
)
from mash.connector.foundation import (
    stable_id,
)
from mash.connectors import dialogue
from mash.connectors.common import (
    compact_json,
)

from .antigravity_proto import (
    _Fields,
    _invalid,
    _message,
    _messages,
    _string,
    _strings,
    _timestamp,
)
from .antigravity_steps import (
    _Outcome,
    _Root,
    _Step,
    _StepMetadata,
    _ToolCall,
)

KIND_ASSISTANT = 15

KIND_GENERIC = 132

KIND_USER = 14

PROVIDER = "antigravity"

RETAINED_LIMIT = 32 * 1024 * 1024

SOURCE_MODEL = 2

SOURCE_USER_EXPLICIT = 4

STATUS_DONE = 3

STATUS_ERROR = 7

TRAJECTORY_KIND_CASCADE = 4

_INTERACTIVE_SOURCES = frozenset({1, 17, 21})


class _Metadata:
    def __init__(self, fields: _Fields) -> None:
        self.workspaces: list[tuple[str, str]] = []
        for workspace in _messages(fields, 1):
            self.workspaces.append((_string(workspace, 1), _string(workspace, 2)))
        self.created_at = _timestamp(_message(fields, 2))
        self.workspace_uris = _strings(fields, 7)
        self.subagent = _message(fields, 8) is not None


def _model_identity(value: str | None) -> str | None:
    """``ModelAttribution::identity``.

    Blank, control, oversized, and ``<synthetic>`` names are absent.
    """

    if not value or value == "<synthetic>":
        return None
    if not value.strip() or len(value.encode()) > 4096:
        return None
    if any(unicodedata.category(char) == "Cc" for char in value):
        return None
    return value


class _ModelMetadata(Protocol):
    chat_model_name: str | None
    model_name: str | None
    generator_model: int
    requested: tuple[str, int] | None


def _model(metadata: _ModelMetadata | None) -> tuple[str | None, str | None]:
    """metadata.rs: (observed, requested) model attribution.

    A ``<synthetic>`` chat or provider name is not an observed model. Rust
    drops it through ``ModelAttribution::observed`` and falls through to the
    other recorded name, then to the positive generator enum.
    """

    if metadata is None:
        return None, None
    observed = _model_identity(metadata.chat_model_name) or _model_identity(
        metadata.model_name
    )
    if observed is None and metadata.generator_model > 0:
        observed = f"antigravity:model:{metadata.generator_model}"
    requested: str | None = None
    if metadata.requested is not None:
        kind, value = metadata.requested
        if value > 0:
            requested = f"antigravity:{kind}:{value}"
    return observed, requested


def _present(value: str) -> str | None:
    return value if value else None


class _Part:
    def __init__(
        self,
        *,
        suffix: str | None,
        role: Role,
        content: str,
        prose: str | None,
        calls: list[ToolCallActivity] | None = None,
        results: list[ToolResultActivity] | None = None,
    ) -> None:
        self.suffix = suffix
        self.role = role
        self.content = content
        self.prose = prose
        self.calls = calls or []
        self.results = results or []
        self.model: str | None = None
        self.model_requested: str | None = None


def _user_part(fields: _Fields) -> _Part:
    response = _string(fields, 2)
    items = _messages(fields, 3)
    if response:
        prose = response
    else:
        prose = "".join(_string(item, 1) for item in items)
        if not prose:
            prose = _string(fields, 1)
    content = prose
    for item in items:
        scope = _message(item, 2)
        if scope is None:
            continue
        block = _message(scope, 11)
        if block is None:
            continue
        block_content = _string(block, 1)
        if block_content:
            content += f"\n{_string(block, 3)}\n{block_content}"
    return _Part(suffix=None, role="user", content=content, prose=prose)


def _call_part(position: int, call: _ToolCall) -> _Part:
    name = _present(call.name)
    input_value: Any = None
    if _present(call.arguments_json) is not None:
        try:
            input_value = json.loads(
                call.arguments_json,
                parse_constant=lambda value: (_ for _ in ()).throw(ValueError(value)),
            )
        except ValueError:
            input_value = call.arguments_json
    content = f"Tool: {name or 'unknown'}"
    if _present(call.arguments_json) is not None:
        content += f"\n{call.arguments_json}"
    return _Part(
        suffix=f"tool:{position}",
        role="assistant",
        content=content,
        prose=None,
        calls=[
            ToolCallActivity(name=name, call_id=_present(call.id), input=input_value)
        ],
    )


def _assistant_parts(fields: _Fields) -> list[_Part]:
    parts: list[_Part] = []
    thinking = _string(fields, 3)
    if not thinking.strip():
        thinking = _string(fields, 16)
    if thinking.strip():
        parts.append(
            _Part(
                suffix="reasoning",
                role="assistant",
                content=f"[Thinking] {thinking}",
                prose=None,
            )
        )
    modified = _string(fields, 8)
    response = _string(fields, 1)
    reply = modified if modified else response
    parts.append(_Part(suffix=None, role="assistant", content=reply, prose=reply))
    for position, call_fields in enumerate(_messages(fields, 7)):
        parts.append(_call_part(position, _ToolCall(call_fields)))
    return parts


def _result_part(
    step: _Step, outcome: _Outcome, metadata: _StepMetadata | None
) -> _Part:
    if outcome.failed:
        is_error: bool | None = True
    elif step.status == STATUS_DONE:
        is_error = False
    elif step.status == STATUS_ERROR:
        is_error = True
    else:
        is_error = None
    call_id: str | None = None
    if metadata is not None and metadata.tool_call is not None:
        call_id = _present(metadata.tool_call.id)
    return _Part(
        suffix=None,
        role="tool",
        content=outcome.text,
        prose=None,
        results=[ToolResultActivity(call_id=call_id, is_error=is_error)],
    )


def _normalize_step(
    *,
    root: _Root,
    metadata: _Metadata,
    index: int,
    step: _Step,
    outcome: _Outcome | None,
    messages: list[Message | ToolCall | ToolResult],
    retained: int,
) -> int:
    kind = step.kind
    if kind == KIND_USER and step.user is None:
        raise _invalid("missing native dialogue payload")
    if kind == KIND_ASSISTANT and step.assistant is None:
        raise _invalid("missing native dialogue payload")
    if step.user is not None and (step.assistant is not None or kind != KIND_USER):
        raise _invalid("native step type and dialogue payload disagree")
    if step.assistant is not None and kind != KIND_ASSISTANT:
        raise _invalid("native step type and dialogue payload disagree")
    answered = step.metadata.tool_call if step.metadata is not None else None
    if step.user is not None:
        parts = [_user_part(step.user)]
    elif step.assistant is not None:
        parts = _assistant_parts(step.assistant)
    elif outcome is not None and (kind == KIND_GENERIC or answered is not None):
        parts = [_result_part(step, outcome, step.metadata)]
    else:
        parts = []
    origin = step.metadata.origin if step.metadata is not None else None
    copied = origin is not None and (
        origin.trajectory != root.trajectory
        or origin.cascade != root.cascade
        or origin.step != index
    )
    shown = (
        root.kind == TRAJECTORY_KIND_CASCADE
        and root.source in _INTERACTIVE_SOURCES
        and not metadata.subagent
        and not copied
        and step.status == STATUS_DONE
    )
    created_at = _timestamp(
        step.metadata.created_at if step.metadata is not None else None
    )
    observed, requested = _model(step.metadata)
    for part in parts:
        if not part.content.strip():
            continue
        author = SOURCE_USER_EXPLICIT if part.role == "user" else SOURCE_MODEL
        visible = shown and step.metadata is not None and step.metadata.source == author
        if part.prose is not None and visible:
            projection = dialogue.visible(part.role, part.prose).strip()
        else:
            projection = ""
        identity = [PROVIDER, root.cascade, root.trajectory, str(index)]
        if part.suffix is not None:
            identity.append(part.suffix)
        if part.role == "assistant":
            part.model = observed
            part.model_requested = requested
        results: list[ToolResultActivity] = []
        for result in part.results:
            execution: Execution | None = None
            if step.metadata is not None:
                status: str | None = None
                if result.is_error is True:
                    status = "error"
                elif step.status == STATUS_DONE:
                    status = "completed"
                elif step.status == STATUS_ERROR:
                    status = "error"
                started = _timestamp(step.metadata.started_at)
                completed = _timestamp(step.metadata.completed_at)
                s = started if started is not None and started >= 0 else None
                c = completed if completed is not None and completed >= 0 else None
                duration = None
                if s is not None and c is not None and c - s >= 0:
                    duration = c - s
                if (
                    status is not None
                    or s is not None
                    or c is not None
                    or duration is not None
                ):
                    execution = Execution(
                        status=status,
                        duration_ms=duration,
                        started_at=s,
                        completed_at=c,
                        duration_source=(
                            "execution_boundaries" if duration is not None else None
                        ),
                    )
            results.append(
                ToolResultActivity(
                    call_id=result.call_id,
                    is_error=result.is_error,
                    execution=execution,
                )
            )
        message = Message(
            id=stable_id("message", identity),
            role=part.role,
            text=part.content,
            dialogue_text=projection,
            at=created_at,
            model=part.model,
            model_requested=part.model_requested,
            tool_calls=part.calls,
            tool_results=results,
        )
        retained += (
            len(part.content.encode())
            + len(projection.encode())
            + _activity_size(part)
            + 512
        )
        if retained > RETAINED_LIMIT:
            raise _invalid("history exceeds retained replay limit")
        messages.append(message)
    return retained


def _activity_size(part: _Part) -> int:
    size = 0
    for call in part.calls:
        size += 128
        size += len((call.name or "").encode())
        size += len((call.call_id or "").encode())
        if call.input is not None:
            size += len(compact_json(call.input).encode())
    for result in part.results:
        size += 64 + len((result.call_id or "").encode())
    return size

"""Copilot chat reply layer split from copilot_chat for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

from mash.connector import (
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

from .copilot_chat_decode import (
    _agent_is_copilot,
    _execution,
    _PartData,
    _reference_label,
    _references,
    _Turn,
    _uri_label,
    _uri_line,
    _uri_location,
    _valid_model_label,
)
from .copilot_chat_fields import (
    _invalid,
)


class _Row:
    def __init__(
        self,
        *,
        origin: str,
        suffix: str | None,
        role: Role,
        content: str,
        projection: str,
        created_at: int | None,
    ) -> None:
        self.origin = origin
        self.suffix = suffix
        self.role = role
        self.content = content
        self.projection = projection
        self.created_at = created_at
        self.tool_calls: list[ToolCallActivity] = []
        self.tool_results: list[ToolResultActivity] = []
        self.model: str | None = None
        self.model_requested: str | None = None


class _Reply:
    """One response in recorded order: passages with rows between them."""

    def __init__(self, *, visible: bool, created_at: int | None) -> None:
        self.rows: list[_Row] = []
        self.visible = visible
        self.created_at = created_at
        self._passage_start: int | None = None
        self._passage_text = ""
        self._passage_references: list[str] = []
        self._named = False

    def _context(
        self,
        suffix: str,
        role: Role,
        content: str,
    ) -> _Row:
        self.flush()
        row = _Row(
            origin="assistant",
            suffix=suffix,
            role=role,
            content=content,
            projection="",
            created_at=self.created_at,
        )
        self.rows.append(row)
        return row

    def _open_passage(self, start: int) -> None:
        if self._passage_start is None:
            self._passage_start = start
            self._passage_text = ""
            self._passage_references = []

    def flush(self) -> None:
        if self._passage_start is None:
            return
        start = self._passage_start
        text = self._passage_text
        references = self._passage_references
        self._passage_start = None
        self._passage_text = ""
        self._passage_references = []
        if not text.strip():
            return
        projection = dialogue.visible("assistant", text) if self.visible else ""
        content = text
        for line in references:
            content += f"\n{line}"
        suffix = f"text:{start}" if self._named else None
        self._named = True
        self.rows.append(
            _Row(
                origin="assistant",
                suffix=suffix,
                role="assistant",
                content=content,
                projection=projection,
                created_at=self.created_at,
            )
        )

    def part(self, index: int, part: _PartData) -> None:
        if part.is_string:
            self._open_passage(index)
            self._passage_text += part.string_text
            return
        kind = part.kind
        if kind is None or kind in ("markdownContent", "markdownVuln"):
            self._open_passage(index)
            self._passage_text += part.text_chain
            return
        if kind == "thinking":
            if part.text_chain.strip():
                self._context(
                    f"thinking:{index}",
                    "assistant",
                    f"[Thinking] {part.text_chain}",
                )
            return
        if kind == "inlineReference":
            reference = part.inline_reference
            label = _reference_label(reference) if reference is not None else None
            if label is None:
                return
            self._open_passage(index)
            self._passage_text += label
            uri = reference[2] if reference is not None else None
            if uri is not None and _uri_label(uri) != _uri_location(uri):
                line = _uri_line(uri, None)
                if line not in self._passage_references:
                    self._passage_references.append(line)
            return
        if kind == "toolInvocationSerialized":
            execution = (
                _execution(part.tool_specific) if part.has_tool_specific else None
            )
            narration_lines = [part.text_chain, part.invocation, part.past_tense]
            if part.has_tool_specific:
                narration_lines.append(compact_json(part.tool_specific))
            narration = "\n".join(line for line in narration_lines if line)
            name = part.tool_id
            content = f"Tool: {name}" if name is not None else "Tool"
            if narration:
                content += f"\n{narration}"
            key = part.tool_call_id if part.tool_call_id is not None else str(index)
            row = self._context(f"tool:{key}", "assistant", content)
            row.tool_calls.append(
                ToolCallActivity(
                    name=name,
                    call_id=part.tool_call_id,
                    input=None,
                    execution=execution,
                )
            )
            if part.has_result_details:
                details = part.result_details
                is_error = (
                    details.get("isError")
                    if isinstance(details, dict)
                    and type(details.get("isError")) is bool
                    else None
                )
                result_row = self._context(
                    f"result:{key}", "tool", compact_json(details)
                )
                result_row.tool_results.append(
                    ToolResultActivity(
                        call_id=part.tool_call_id,
                        is_error=is_error,
                        execution=execution,
                    )
                )
            return
        # kind == "other": uninterpreted parts sit beside the reply.
        if part.text_chain:
            self._context(f"context:{index}", "assistant", part.text_chain)


def _normalize(
    session_id: str, requests: list[_Turn]
) -> tuple[list[Message | ToolCall | ToolResult], str | None, int | None]:
    messages: list[Message | ToolCall | ToolResult] = []
    identities: set[str] = set()
    summary_title: str | None = None
    summary_updated: int | None = None
    for request in requests:
        completed = request.completed_at()
        if (
            not request.request_id.strip()
            or request.request_id in identities
            or (request.timestamp is not None and request.timestamp < 0)
            or (completed is not None and completed < 0)
        ):
            raise _invalid("invalid request identity or timestamp")
        identities.add(request.request_id)
        visible = (
            not request.hidden_from_transcript
            and not request.is_hidden
            and _agent_is_copilot(request.agent_extension)
        )
        typed = not request.prompt_hidden and not request.is_system_initiated
        observed = _valid_model_label(request.resolved_model)
        requested = _valid_model_label(request.model_id)
        user_text = request.message_text
        projection = dialogue.visible("user", user_text) if visible and typed else ""
        content = user_text
        if content.strip():
            for line in _references(request.variables):
                content += f"\n{line}"
        reply = _Reply(
            visible=visible,
            created_at=completed if completed is not None else request.timestamp,
        )
        reply.rows.append(
            _Row(
                origin="user",
                suffix=None,
                role="user" if typed else "system",
                content=content,
                projection=projection,
                created_at=request.timestamp,
            )
        )
        for index, part in enumerate(request.response or []):
            reply.part(index, part)
        reply.flush()
        for row in reply.rows:
            if row.role == "assistant":
                row.model = observed
                row.model_requested = requested
            elif row.role == "user":
                row.model_requested = requested
            if not row.content.strip():
                continue
            identity = ["copilot-chat", session_id, request.request_id, row.origin]
            if row.suffix is not None:
                identity.append(row.suffix)
            message = Message(
                id=stable_id("message", identity),
                role=row.role,  # type: ignore[arg-type]
                text=row.content,
                dialogue_text=row.projection,
                at=row.created_at,
                model=row.model,
                model_requested=row.model_requested,
                tool_calls=row.tool_calls,
                tool_results=row.tool_results,
            )
            messages.append(message)
            if row.created_at is not None:
                summary_updated = (
                    row.created_at
                    if summary_updated is None
                    else max(summary_updated, row.created_at)
                )
            if summary_title is None and row.role == "user":
                summary_title = dialogue.title(row.projection)
    return messages, summary_title, summary_updated

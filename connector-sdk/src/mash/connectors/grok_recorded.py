"""Grok recorded layer split from grok_agent for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

from collections import deque

from mash.connector import (
    Execution,
    Role,
    ToolCallActivity,
    ToolResultActivity,
)
from mash.connector.foundation import (
    stable_id,
)
from mash.connectors.common import (
    compact_json,
)

from .grok_decode import (
    _NativeMessage,
    _projection,
)
from .grok_fields import (
    _invalid,
    _label,
)
from .grok_proto import (
    _WIRE_LENGTH,
    _bool_opt,
    _bytes_list,
    _Fields,
    _i32_opt,
    _last,
    _parse_fields,
    _proto_timestamp,
    _ProtoRoot,
    _string_last,
    _string_opt,
    _u64_opt,
)
from .grok_store import (
    _AgentStore,
)


def _grow(length: int, capacity: int, extra: int) -> tuple[int, int]:
    """Rust ``String`` amortized growth. The first allocation is at least 8 bytes."""

    new_length = length + extra
    if new_length <= capacity:
        return new_length, capacity
    grown = max(capacity * 2, new_length)
    if grown < 8:
        grown = 8
    return new_length, grown


class _Canonical:
    """Canonical prose built the way ``cursor/text.rs`` grows its ``String``."""

    def __init__(self) -> None:
        self.parts: list[str] = []
        self.length = 0
        self.capacity = 0

    def push_str(self, text: str) -> None:
        extra = len(text.encode())
        if extra:
            self.parts.append(text)
        self.length, self.capacity = _grow(self.length, self.capacity, extra)

    def push_newline(self) -> None:
        self.parts.append("\n")
        self.length, self.capacity = _grow(self.length, self.capacity, 1)

    def take(self) -> tuple[str, int]:
        text = "".join(self.parts)
        capacity = self.capacity
        self.parts.clear()
        self.length = 0
        self.capacity = 0
        return text, capacity


class _Entry:
    def __init__(
        self,
        role: Role,
        canonical: str,
        projection: str,
        call: ToolCallActivity | None = None,
        result: ToolResultActivity | None = None,
        canonical_capacity: int | None = None,
    ) -> None:
        self.role = role
        self.canonical = canonical
        self.projection = projection
        self.call = call
        self.result = result
        # ``format!`` strings are exact; prose keeps the grown ``String`` capacity.
        self.canonical_capacity = (
            len(canonical.encode())
            if canonical_capacity is None
            else canonical_capacity
        )

    def retained(self) -> int:
        total = self.canonical_capacity + len(self.projection.encode()) + 512
        for activity in (self.call, self.result):
            if activity is not None:
                total += 256
        return total


def _file_label(filename: str | None) -> str:
    """Substitute ``attachment`` only when the filename is missing.

    Rust is ``filename.as_deref().unwrap_or("attachment")``.
    """

    name = "attachment" if filename is None else filename
    return f"File: {name}"


def _entries(message: _NativeMessage) -> list[_Entry]:
    entries: list[_Entry] = []
    prose_canonical = _Canonical()
    prose_projection: list[str] = []

    def flush() -> None:
        canonical, capacity = prose_canonical.take()
        if not canonical:
            return
        projection = _projection(message.role, "".join(prose_projection))
        entries.append(
            _Entry(
                message.role,
                canonical,
                projection,
                canonical_capacity=capacity,
            )
        )
        prose_projection.clear()

    def context(text: str) -> None:
        if prose_canonical.length:
            prose_canonical.push_newline()
        prose_canonical.push_str(text)
        prose_canonical.push_newline()

    if isinstance(message.content, str):
        prose_canonical.push_str(message.content)
        prose_projection.append(message.content)
    else:
        for part in message.content:
            if part.kind == "text":
                prose_canonical.push_str(part.text)
                prose_projection.append(part.text)
            elif part.kind == "file":
                context(_file_label(part.filename))
            elif part.kind == "image":
                context("Image attachment")
            elif part.kind == "unknown":
                context("Unknown message part")
            elif part.kind == "redacted":
                pass
            elif part.kind == "reasoning":
                flush()
                if part.text.strip():
                    entries.append(_Entry("assistant", f"[Thinking] {part.text}", ""))
            elif part.kind == "tool-call":
                flush()
                entries.append(
                    _Entry(
                        "assistant",
                        f"Tool: {part.tool_name}\n{compact_json(part.args)}",
                        "",
                        call=ToolCallActivity(
                            name=_label(part.tool_name),
                            call_id=_label(part.tool_call_id),
                            input=part.args,
                        ),
                    )
                )
            elif part.kind == "tool-result":
                flush()
                result = part.result
                if isinstance(result, str):
                    output = result
                elif result is None:
                    output = ""
                else:
                    output = compact_json(result)
                if not output.strip():
                    output = f"Tool result: {part.tool_name}"
                entries.append(
                    _Entry(
                        "tool",
                        output,
                        "",
                        result=ToolResultActivity(
                            call_id=_label(part.tool_call_id),
                            is_error=part.is_error,
                        ),
                    )
                )
    flush()
    return entries


def _evidence_key(role: str, text: str) -> str:
    return stable_id("cursor-evidence", [role, text])


def _boundaries(
    status: str | None, start: int | None, end: int | None
) -> Execution | None:
    """Execution::boundaries(...).present() with SDK field names."""

    started = start if start is not None and start >= 0 else None
    completed = end if end is not None and end >= 0 else None
    duration = None
    if started is not None and completed is not None and completed >= started:
        duration = completed - started
    if status is None and started is None and completed is None and duration is None:
        return None
    return Execution(
        status=status,
        duration_ms=duration,
        started_at=started,
        completed_at=completed,
        duration_source="execution_boundaries" if duration is not None else None,
    )


class _Recorded:
    def __init__(self) -> None:
        self.dialogue: dict[str, deque[tuple[bool, int | None]]] = {}
        self.tools: dict[str, Execution | None] = {}

    def push(
        self, role: str, content: str, visible: bool, timestamp: int | None
    ) -> None:
        key = _evidence_key(role, _projection(role, content))
        self.dialogue.setdefault(key, deque()).append((visible, timestamp))

    def tool(self, fields: _Fields) -> None:
        call_id = _label(_string_last(fields, 57))
        if call_id is None:
            return
        execution = _boundaries(
            None,
            _proto_timestamp(_u64_opt(fields, 59)),
            _proto_timestamp(_u64_opt(fields, 60)),
        )
        if call_id in self.tools:
            self.tools[call_id] = None
        else:
            self.tools[call_id] = execution

    def apply(self, entry: _Entry) -> None:
        call = entry.call
        if call is not None and call.call_id is not None:
            entry.call = ToolCallActivity(
                name=call.name,
                call_id=call.call_id,
                input=call.input,
                execution=self.tools.get(call.call_id),
            )
        result = entry.result
        if result is not None and result.call_id is not None:
            entry.result = ToolResultActivity(
                call_id=result.call_id,
                is_error=result.is_error,
                execution=self.tools.get(result.call_id),
            )


def _oneof(fields: _Fields, tags: tuple[int, ...]) -> tuple[int, bytes] | None:
    chosen: tuple[int, bytes] | None = None
    for tag, wire, value in fields:
        if tag in tags:
            if wire != _WIRE_LENGTH:
                raise _invalid("invalid native oneof wire type")
            assert isinstance(value, bytes)
            chosen = (tag, value)
    return chosen


def _recorded_current(store: _AgentStore, root: _ProtoRoot) -> _Recorded:
    recorded = _Recorded()
    for turn_id in root.turns:
        turn_fields = store.protobuf_fields(turn_id, (1,))
        kind = _oneof(turn_fields, (1, 2))
        if kind is None or kind[0] != 1:
            continue
        turn = _parse_fields(kind[1])
        user_id = _last(turn, 1, _WIRE_LENGTH)
        if user_id is None:
            raise _invalid("agent turn has no user record")
        assert isinstance(user_id, bytes)
        steps = _bytes_list(turn, 2)
        # AgentTurn.user is a blob identity, as the steps are: the User
        # record is itself a stored protobuf blob (evidence.rs).
        user = store.protobuf_fields(user_id, ())
        text = _string_last(user, 1)
        text_blob = _last(user, 18, _WIRE_LENGTH)
        if text_blob is not None:
            assert isinstance(text_blob, bytes)
            raw = store.blob(text_blob)
            try:
                external = raw.decode("utf-8")
            except UnicodeDecodeError:
                raise _invalid("invalid external user text") from None
            if text and text != external:
                raise _invalid("external and inline user text disagree")
            content = external
        else:
            content = text
        simulated = _bool_opt(user, 5)
        reason = _i32_opt(user, 9)
        visible = (
            simulated is not True
            and (reason is None or reason == 0)
            and _string_opt(user, 27) is None
        )
        started = _u64_opt(user, 25)
        completed = _u64_opt(user, 26)
        recorded.push(
            "user",
            content,
            visible,
            _proto_timestamp(started if started is not None else completed),
        )
        for step_id in steps:
            step_fields = store.protobuf_fields(step_id, (1, 2))
            step_kind = _oneof(step_fields, (1, 2, 3))
            if step_kind is None:
                continue
            if step_kind[0] == 1:
                assistant = _parse_fields(step_kind[1])
                a_started = _u64_opt(assistant, 2)
                a_completed = _u64_opt(assistant, 3)
                recorded.push(
                    "assistant",
                    _string_last(assistant, 1),
                    True,
                    _proto_timestamp(
                        a_started if a_started is not None else a_completed
                    ),
                )
            elif step_kind[0] == 2:
                recorded.tool(_parse_fields(step_kind[1]))
    return recorded

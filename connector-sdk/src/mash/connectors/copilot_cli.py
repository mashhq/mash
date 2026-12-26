"""Copilot CLI reader: `events.jsonl` session logs.

A faithful port of the Rust reader in `crates/mash-ingest/src/copilot.rs`
(+ `copilot/reading.rs`). One file is one session; events chain into
per-lane context threads (the main lane plus one per subagent / parent
tool call); an assistant event splits into reasoning, reply, and one
message per tool request; a line that is not JSON stops interpretation of
the file and is reported as read diagnostics, never as a chat.
"""

from __future__ import annotations

import json
from collections.abc import Iterator
from pathlib import Path
from typing import Any

from mash.connector import (
    JSON,
    Chat,
    Message,
    ReadDiagnostics,
    Role,
    Source,
    ToolCall,
    ToolCallActivity,
    ToolResult,
    ToolResultActivity,
    serve,
)
from mash.connector.foundation import SourceProblem, connector_source_key, stable_id
from mash.connectors import dialogue
from mash.connectors.common import (
    Located,
    compact_json,
    discover_from,
    iter_json_lines,
    parse_rfc3339_ms,
    read_stable,
    serde_json_error,
    stamp_plain_file,
)
from mash.connectors.enrichment import enrich
from mash.connectors.registry import register

PROVIDER = "copilot"
MAX_PENDING_EXECUTIONS = 65_536


def _accept(path: Path, explicit: bool) -> bool:
    if explicit:
        return path.suffix.lower() == ".jsonl"
    return path.name == "events.jsonl"


def _enumerate(roots: tuple[Path, ...]) -> Iterator[Located | SourceProblem]:
    from mash.connector.foundation import walk_roots

    for item in walk_roots(roots, _accept):
        if isinstance(item, SourceProblem):
            yield item
            continue
        stamp = stamp_plain_file(item)
        yield Located(
            source=stamp.source(connector_source_key(item)),
            path=item,
            stamp=stamp,
        )


def discover(roots: tuple[Path, ...]) -> tuple[list[Source], bool]:
    return discover_from(_enumerate, roots)


def read(
    roots: tuple[Path, ...], source: Source
) -> tuple[Source, Chat | None, ReadDiagnostics]:
    return read_stable(_enumerate, _parse, roots, source)


def main() -> None:
    serve(discover, enrich(read, "copilot"), read_batch=True, read_current=True)


# ---------------------------------------------------------------------------
# Event parsing (copilot/reading.rs + the Payload model in copilot.rs)


class _HardError(Exception):
    """A parse failure the Rust reader reports as `failed/read_failed`."""


def _guarded_lines(path: Path) -> tuple[list[tuple[int, str]], ReadDiagnostics]:
    """Split a log into interpretable lines and unreadable-line diagnostics.

    Mirrors `Unreadable::lines` + `guarded`: blank lines are skipped; the
    first non-JSON line stops interpretation there (later good lines are
    not read), while every bad line in the file is counted.
    """

    diagnostics = ReadDiagnostics()
    usable: list[tuple[int, str]] = []
    stopped = False
    for number, raw in iter_json_lines(path):
        text = raw.decode("utf-8", errors="replace")
        if not text.strip():
            continue
        issue = serde_json_error(raw)
        if issue is not None:
            column, category = issue
            diagnostics.record(
                provider=PROVIDER,
                source=str(path),
                line=number,
                column=column,
                category=category,
            )
            stopped = True
            continue
        try:
            json.loads(
                text,
                parse_constant=lambda value: (_ for _ in ()).throw(ValueError(value)),
            )
        except ValueError:
            # Defensive fallback: the scanner has already vouched for the
            # line's shape, so this should never fire; it keeps a stdlib
            # refusal (a NaN / Infinity constant) from escaping as a crash
            # if the two parsers ever disagree.
            diagnostics.record(
                provider=PROVIDER,
                source=str(path),
                line=number,
                column=1,
                category="syntax",
            )
            stopped = True
            continue
        if not stopped:
            usable.append((number, text))
    return usable, diagnostics


def _timestamp(value: object) -> int:
    parsed = parse_rfc3339_ms(value)
    if parsed is None:
        raise _HardError("invalid Copilot event timestamp")
    return parsed


def _event(text: str) -> dict[str, Any]:
    try:
        value = json.loads(text)
    except ValueError as error:
        raise _HardError("invalid Copilot session event") from error
    if not isinstance(value, dict):
        raise _HardError("invalid Copilot session event")
    return value


def _payload(event: dict[str, Any]) -> tuple[str, dict[str, Any]]:
    kind = event.get("type")
    if not isinstance(kind, str):
        raise _HardError("invalid Copilot session event")
    data = event.get("data")
    return kind, data if isinstance(data, dict) else {}


def _workspace(data: dict[str, Any]) -> dict[str, Any] | None:
    context = data.get("context")
    if not isinstance(context, dict):
        return None
    if context.get("pendingGitContext"):
        return None
    return context


class _Part:
    def __init__(
        self,
        *,
        suffix: str | None,
        role: Role,
        canonical: str,
        projection: str,
        model: str | None = None,
        tool_calls: list[ToolCallActivity] | None = None,
        tool_results: list[ToolResultActivity] | None = None,
    ) -> None:
        self.suffix = suffix
        self.role = role
        self.canonical = canonical
        self.projection = projection
        self.model = model
        self.tool_calls = tool_calls or []
        self.tool_results = tool_results or []


def _prose(role: Role, canonical: str, searchable: bool) -> _Part:
    return _Part(
        suffix=None,
        role=role,
        canonical=canonical,
        projection=dialogue.visible(role, canonical) if searchable else "",
    )


def _thinking(content: str) -> _Part:
    return _Part(
        suffix=None,
        role="assistant",
        canonical=f"[Thinking] {content}",
        projection="",
    )


def _call(call_id: object, name: str, arguments: JSON) -> _Part:
    canonical = f"Tool: {name}"
    if arguments is not None:
        canonical = f"{canonical}\n{compact_json(arguments)}"
    return _Part(
        suffix=None,
        role="assistant",
        canonical=canonical,
        projection="",
        tool_calls=[
            ToolCallActivity(
                name=name,
                call_id=call_id if isinstance(call_id, str) else None,
                input=arguments,
            )
        ],
    )


def _parts(
    kind: str,
    data: dict[str, Any],
    *,
    main: bool,
    requested: set[str],
) -> list[_Part]:
    if kind == "user.message":
        content = data.get("content")
        if not isinstance(content, str):
            raise _HardError("invalid Copilot user message")
        source = data.get("source")
        human = source is None or source == "user"
        searchable = main and not data.get("isAutopilotContinuation") and human
        return [_prose("user", content, searchable)]
    if kind == "assistant.message":
        content = data.get("content")
        if not isinstance(content, str):
            raise _HardError("invalid Copilot assistant message")
        model = data.get("model")
        model = model if isinstance(model, str) else None
        parts: list[_Part] = []
        reasoning = data.get("reasoningText")
        if isinstance(reasoning, str) and reasoning.strip():
            part = _thinking(reasoning)
            part.suffix = "reasoning"
            part.model = model
            parts.append(part)
        reply = _prose("assistant", content, main)
        reply.model = model
        parts.append(reply)
        tool_requests = data.get("toolRequests")
        if isinstance(tool_requests, list):
            for index, tool in enumerate(tool_requests):
                if not isinstance(tool, dict):
                    raise _HardError("invalid Copilot tool request")
                call_id = tool.get("toolCallId")
                name = tool.get("name")
                if not isinstance(name, str):
                    raise _HardError("invalid Copilot tool request")
                suffix = (
                    f"tool:{call_id}" if isinstance(call_id, str) else f"tool:{index}"
                )
                if isinstance(call_id, str):
                    requested.add(call_id)
                part = _call(call_id, name, tool.get("arguments"))
                part.suffix = suffix
                part.model = model
                parts.append(part)
        return parts
    if kind == "assistant.reasoning":
        content = data.get("content")
        if not isinstance(content, str):
            raise _HardError("invalid Copilot reasoning event")
        return [_thinking(content)]
    if kind == "system.message":
        content = data.get("content")
        if not isinstance(content, str):
            raise _HardError("invalid Copilot system message")
        return [_Part(suffix=None, role="system", canonical=content, projection="")]
    if kind == "session.compaction_complete":
        summary = data.get("summaryContent")
        if isinstance(summary, str):
            return [_Part(suffix=None, role="system", canonical=summary, projection="")]
        return []
    if kind == "session.context_cleared":
        initial = data.get("initialMessage")
        if isinstance(initial, str):
            return [_Part(suffix=None, role="system", canonical=initial, projection="")]
        return []
    if kind == "tool.execution_start":
        call_id = data.get("toolCallId")
        if isinstance(call_id, str) and call_id in requested:
            return []
        name = data.get("toolName")
        if not isinstance(name, str):
            raise _HardError("invalid Copilot tool start")
        return [_call(call_id, name, data.get("arguments"))]
    if kind == "tool.execution_complete":
        result = data.get("result")
        content = ""
        if isinstance(result, dict):
            detailed = result.get("detailedContent")
            plain = result.get("content")
            content = (
                detailed
                if isinstance(detailed, str)
                else plain
                if isinstance(plain, str)
                else ""
            )
        error = data.get("error")
        failed = isinstance(error, dict)
        if failed:
            message = error.get("message")
            if not isinstance(message, str):
                raise _HardError("invalid Copilot tool error")
            content = f"{content}\n{message}" if content else message
        success = data.get("success")
        if isinstance(success, bool):
            is_error: bool | None = not success
        elif failed:
            is_error = True
        else:
            is_error = None
        call_id = data.get("toolCallId")
        return [
            _Part(
                suffix=None,
                role="tool",
                canonical=content,
                projection="",
                tool_results=[
                    ToolResultActivity(
                        call_id=call_id if isinstance(call_id, str) else None,
                        is_error=is_error,
                    )
                ],
            )
        ]
    return []


def _parse(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    path = located.path
    lines, diagnostics = _guarded_lines(path)
    if diagnostics.malformed_records:
        return None, diagnostics
    if not lines:
        raise _HardError("Copilot session header is missing")
    events = [_event(text) for _, text in lines]
    header = events[0]
    _timestamp(header.get("timestamp"))
    if (
        header.get("ephemeral")
        or not str(header.get("id") or "").strip()
        or header.get("parentId") is not None
        or header.get("agentId") is not None
    ):
        raise _HardError("invalid Copilot session header")
    kind, start = _payload(header)
    if kind != "session.start":
        raise _HardError("Copilot session.start header is missing")
    session_id = start.get("sessionId")
    if (
        start.get("version") != 1
        or not isinstance(session_id, str)
        or not session_id.strip()
    ):
        raise _HardError("unsupported Copilot session version or empty identity")
    created_at = _timestamp(start.get("startTime"))
    updated_at = created_at
    workspace = _workspace(start)
    seen_ids: set[str] = set()
    first_id = header.get("id")
    assert isinstance(first_id, str)
    seen_ids.add(first_id)
    heads: dict[str | None, str] = {}
    requested: set[str] = set()
    pending_starts: dict[tuple[str | None, str], int | None] = {}
    messages: list[Message | ToolCall | ToolResult] = []
    title: str | None = None
    for event in events[1:]:
        event_id = event.get("id")
        if (
            not isinstance(event_id, str)
            or not event_id.strip()
            or event.get("parentId") == event_id
            or event_id in seen_ids
        ):
            raise _HardError("empty, duplicate or self-parented Copilot event identity")
        seen_ids.add(event_id)
        if event.get("ephemeral"):
            continue
        time = _timestamp(event.get("timestamp"))
        updated_at = max(updated_at, time)
        kind, data = _payload(event)
        if kind == "session.start":
            raise _HardError("multiple Copilot session headers")
        agent_id = event.get("agentId")
        parent_tool = (
            data.get("parentToolCallId")
            if kind
            in ("assistant.message", "tool.execution_start", "tool.execution_complete")
            else None
        )
        lane: str | None = (
            agent_id
            if isinstance(agent_id, str)
            else parent_tool
            if isinstance(parent_tool, str)
            else None
        )
        if lane is None and workspace is None:
            if kind == "session.context_changed":
                workspace = _workspace({"context": data})
            elif kind == "session.resume":
                workspace = _workspace(data)
        if kind == "session.context_cleared":
            heads.pop(lane, None)
        if kind == "tool.execution_start":
            call_id = data.get("toolCallId")
            if isinstance(call_id, str):
                if len(pending_starts) >= MAX_PENDING_EXECUTIONS:
                    raise _HardError("too many pending Copilot tool executions")
                key = (lane, call_id)
                if key in pending_starts:
                    pending_starts[key] = None
                else:
                    pending_starts[key] = time
        elif kind == "tool.execution_complete":
            call_id = data.get("toolCallId")
            if isinstance(call_id, str):
                pending_starts.pop((lane, call_id), None)
        for part in _parts(kind, data, main=lane is None, requested=requested):
            if not part.canonical.strip():
                continue
            identity = [PROVIDER, session_id, event_id]
            if part.suffix is not None:
                identity.append(part.suffix)
            message_id = stable_id("message", identity)
            parent = heads.get(lane)
            message = Message(
                id=message_id,
                role=part.role,
                text=part.canonical,
                dialogue_text=part.projection,
                at=time,
                parent=parent if parent is not None else "",
                model=part.model,
                tool_calls=part.tool_calls,
                tool_results=part.tool_results,
            )
            messages.append(message)
            heads[lane] = message_id
            if title is None and part.role == "user":
                title = dialogue.title(part.projection)
    project = repository = None
    if workspace is not None:
        cwd = workspace.get("cwd")
        repo = workspace.get("repository")
        project = cwd if isinstance(cwd, str) and cwd else None
        repository = repo if isinstance(repo, str) and repo else None
    chat = Chat(
        id=stable_id("session", [PROVIDER, session_id]),
        title=title,
        project=project,
        repository=repository,
        started_at=created_at,
        updated_at=updated_at,
        messages=messages,
    )
    return chat, ReadDiagnostics()


register(
    "copilot-cli",
    module="mash.connectors.copilot_cli",
    rust_provider="copilot",
)


if __name__ == "__main__":
    main()

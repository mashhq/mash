"""Grok agent layer split from grok for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

from mash.connector import (
    Chat,
    Message,
    ReadDiagnostics,
    SubagentInfo,
    ToolCall,
    ToolResult,
)
from mash.connector.foundation import (
    stable_id,
)
from mash.connectors import dialogue
from mash.connectors.common import (
    Located,
)

from .grok_decode import (
    _decode_message,
    _NativeMessage,
    _spoken,
    _working_directory,
)
from .grok_fields import (
    _file_uri_path,
    _invalid,
    _label,
    _modified_ms,
    _session_scope,
    _unique,
)
from .grok_proto import (
    _bytes_list,
    _proto_timestamp,
    _ProtoRoot,
)
from .grok_recorded import (
    _entries,
    _Entry,
    _evidence_key,
    _Recorded,
    _recorded_current,
)
from .grok_store import (
    _AgentStore,
)
from .grok_titles import _first_user_title

CURSOR = "cursor"

_MAX_MESSAGES = 65_536

_RETAINED_LIMIT = 32 * 1024 * 1024


class _Accumulator:
    def __init__(self, provider: str, session: str) -> None:
        self.provider = provider
        self.session = session
        self.items: list[Message | ToolCall | ToolResult] = []
        self.occurrences: dict[str, int] = {}
        self.retained = 0
        self.working_directory: str | None = None

    def push_entries(
        self,
        message: _NativeMessage,
        entries: list[_Entry],
        *,
        hidden: bool,
        created_at: int | None,
    ) -> None:
        if self.working_directory is None and message.role == "user":
            self.working_directory = _working_directory(message)
        for entry in entries:
            projection = "" if hidden else entry.projection
            if not entry.canonical.strip():
                continue
            self.retained += (
                len(entry.canonical.encode())
                + len(projection.encode())
                + (256 if entry.call is not None or entry.result is not None else 0)
                + 512
            )
            if self.retained > _RETAINED_LIMIT or len(self.items) == _MAX_MESSAGES:
                raise _invalid("normalized history exceeds the retained replay limit")
            fingerprint = stable_id("turn", [entry.role, entry.canonical])
            occurrence = self.occurrences.get(fingerprint, 0)
            self.occurrences[fingerprint] = occurrence + 1
            self.items.append(
                Message(
                    id=stable_id(
                        "message",
                        [
                            self.provider,
                            self.session,
                            fingerprint,
                            str(occurrence),
                        ],
                    ),
                    role=entry.role,
                    text=entry.canonical,
                    dialogue_text=projection,
                    at=created_at,
                    tool_calls=[entry.call] if entry.call is not None else [],
                    tool_results=[entry.result] if entry.result is not None else [],
                )
            )


def _parse_agent(located: Located) -> tuple[Chat | None, ReadDiagnostics]:
    path = located.path
    store = _AgentStore(path)
    try:
        metadata = store.metadata()
        if located.session != metadata["agent_id"]:
            raise _invalid(
                "Cursor Agent: source and native session identities disagree"
            )
        try:
            root_id = bytes.fromhex(metadata["latest_root_blob_id"])
        except ValueError:
            raise _invalid("Cursor Agent: invalid root identity") from None
        if root_id:
            root = _ProtoRoot(store.protobuf_fields(root_id, (21,)))
        else:
            root = _ProtoRoot([])
        if root.turns and not root.messages and not root.archives:
            raise _invalid(
                "Cursor Agent: native turns have no reachable transcript history"
            )
        recorded = _recorded_current(store, root)
        scope = _session_scope(path, metadata["agent_id"])
        child = "subagent" in metadata
        accumulator = _Accumulator(CURSOR, scope)
        turns_recorded = bool(root.turns)
        for archive_id in root.archives:
            archive = store.protobuf_fields(archive_id, ())
            for message_id in _bytes_list(archive, 1):
                message = _decode_message(store.blob(message_id))
                _push_agent(
                    accumulator,
                    message,
                    recorded,
                    child,
                    origin="archive",
                    turns_recorded=turns_recorded,
                )
        for message_id in root.messages:
            message = _decode_message(store.blob(message_id))
            _push_agent(
                accumulator,
                message,
                recorded,
                child,
                origin="current",
                turns_recorded=turns_recorded,
            )
    finally:
        store.close()
    created_at: int
    if root.started_at is not None:
        started = _proto_timestamp(root.started_at)
        assert started is not None
        created_at = started
    else:
        created_at = metadata["created_at"]
    message_times = [
        item.at
        for item in accumulator.items
        if isinstance(item, Message) and item.at is not None
    ]
    if message_times:
        updated_at = max(message_times)
    else:
        modified = _modified_ms(path)
        updated_at = max(modified, created_at) if modified is not None else created_at
    project = _unique(
        found for uri in root.workspaces if (found := _file_uri_path(uri)) is not None
    )
    if project is None:
        project = accumulator.working_directory
    repository = _unique(p for p in root.repositories if p.strip())
    title = dialogue.title(metadata["name"])
    if title == "New Agent":
        title = None
    if title is None:
        title = _first_user_title(accumulator.items)
    subagent = None
    if child:
        info = metadata["subagent"]
        parent_scope = _session_scope(path, info["parentAgentId"].strip())
        subagent = SubagentInfo(
            parent=stable_id("session", [CURSOR, parent_scope]),
            label=_label(metadata["name"]),
            role=_label(info["type"]),
            spawn_call_id=info["toolCallId"].strip(),
        )
    chat = Chat(
        id=stable_id("session", [CURSOR, scope]),
        title=title,
        project=project,
        repository=repository,
        started_at=created_at,
        updated_at=updated_at,
        subagent=subagent,
        messages=accumulator.items,
    )
    return chat, ReadDiagnostics()


def _push_agent(
    accumulator: _Accumulator,
    message: _NativeMessage,
    recorded: _Recorded,
    child: bool,
    *,
    origin: str,
    turns_recorded: bool,
) -> None:
    evidence: tuple[bool, int | None] | None = None
    if origin == "current":
        queue = recorded.dialogue.get(_evidence_key(message.role, _spoken(message)))
        if queue:
            evidence = queue.popleft()
    hidden = (
        child
        or message.is_summary
        or (evidence is not None and not evidence[0])
        or (
            turns_recorded
            and origin == "current"
            and message.role == "user"
            and evidence is None
        )
    )
    entries = _entries(message)
    if origin == "current":
        for entry in entries:
            recorded.apply(entry)
    accumulator.push_entries(
        message,
        entries,
        hidden=hidden,
        created_at=evidence[1] if evidence is not None else None,
    )

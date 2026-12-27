"""Claude identity layer split from claude for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from __future__ import annotations

import heapq
from typing import Any

from mash.connector.foundation import (
    stable_id,
)

from .claude_content import (
    _Unprovable,
)
from .claude_records import (
    _Extracted,
    _Record,
)

type _Ancestry = tuple[str, str | None]


class _FoldMessage:
    def __init__(self, extracted: _Extracted, fold_id: str) -> None:
        self.native_id = fold_id
        self.role = extracted.role
        self.content = extracted.content
        self.dialogue_text = extracted.dialogue_text
        self.created_at = extracted.created_at
        self.calls = extracted.calls
        self.results = extracted.results
        self.attachments = extracted.attachments
        self.model_observed = extracted.model_observed


def _known(link: tuple[str, str | None]) -> _Ancestry:
    return link  # type: ignore[return-value]


class _Identity:
    def __init__(self) -> None:
        self.parents: dict[str, _Ancestry] = {}
        self.keys: list[str | None] = []
        self.agent: str | None = None
        self.conflicting_agents = False
        self.unmarked_agent_record = False
        self.session: str | None = None
        self.sessions: set[str] = set()
        self.transitions: set[int] = set()
        # Replay state (replay.rs).
        self.anchor: str | None = None
        self.last_duplicate: str | None = None
        self.duplicates: dict[str, _Ancestry] = {}

    # -- replay.rs ----------------------------------------------------------

    def _replay_clear(self) -> None:
        self.anchor = None
        self.last_duplicate = None
        self.duplicates.clear()

    def interrupt(self) -> None:
        self._replay_clear()

    def _replay_observe(self, raw: _Record) -> None:
        boundary = (
            raw.kind == "system"
            and raw.subtype == "compact_boundary"
            and raw.parent[0] == "root"
        )
        parent = raw.parent
        uuid = raw.uuid
        if uuid is None:
            if raw.kind in ("user", "assistant"):
                self._replay_clear()
            return
        known = self.parents.get(uuid)
        if known is not None:
            if self.last_duplicate is None:
                self.duplicates.clear()
            saved = self.duplicates.get(uuid)
            if known[0] != "ambiguous" and known != parent:
                if (
                    saved is None
                    or saved[0] != "parent"
                    and saved[0] != "root"
                    and saved[0] != "missing"
                ):
                    # saved is not a Known ancestry
                    if saved is None or saved == ("ambiguous", None):
                        self.duplicates[uuid] = known
                self.parents[uuid] = ("ambiguous", None)
            elif saved is None:
                self.duplicates[uuid] = ("ambiguous", None)
            self.last_duplicate = uuid
            return
        proven = False
        if boundary and self.anchor is not None:
            proven = (
                raw.logical_parent == self.anchor
                and self.anchor not in self.duplicates
                and raw.preserved_tail is not None
                and raw.preserved_tail == self.anchor
            )
        if proven:
            for key, original in self.duplicates.items():
                if original != ("ambiguous", None):
                    self.parents[key] = original
        linked_hook = (
            raw.kind == "system"
            and raw.subtype == "stop_hook_summary"
            and self.last_duplicate is not None
            and parent == ("parent", self.last_duplicate)
        )
        if linked_hook:
            self.last_duplicate = None
        else:
            self._replay_clear()
        self.anchor = uuid
        self.parents[uuid] = _known(parent)

    # -- claude.rs Identity ---------------------------------------------------

    def observe(self, raw: _Record) -> None:
        agent = raw.agent_id
        if agent:
            if self.agent is not None and self.agent != agent:
                self.conflicting_agents = True
            if self.agent is None:
                self.agent = agent
            dialogue_record = raw.kind in ("user", "assistant")
            self.unmarked_agent_record |= (
                dialogue_record and raw.is_sidechain is not True
            )
        self._replay_observe(raw)

    def capture_session(self, next_session: str | None) -> None:
        if next_session is None or self.session == next_session:
            return
        if next_session in self.sessions:
            raise _Unprovable("Claude transcript interleaves session identities")
        self.sessions.add(next_session)
        if self.session is not None:
            self.transitions.add(len(self.keys))
        self.session = next_session

    def thread_id(self, fallback: str) -> str:
        session = self.session if self.session is not None else fallback
        if self.agent is None:
            return session
        return stable_id("claude-agent", [session, self.agent])

    def normalize(
        self, thread: str, messages: list[_FoldMessage]
    ) -> list[tuple[_FoldMessage, str | None]]:
        """parsers/claude.rs::normalize + claude.rs::reconcile (all current)."""

        if self.conflicting_agents:
            raise _Unprovable("Claude transcript contains multiple agent identities")
        if len(messages) != len(self.keys):
            raise _Unprovable("Claude message identities are incomplete")
        first: dict[str, int] = {}
        for position, key in enumerate(self.keys):
            if key is not None and key not in first:
                first[key] = position
        contributions: list[tuple[_FoldMessage, str | None]] = []
        previous: tuple[str, int | None] | None = None  # (id, position)
        for ordinal, message in enumerate(messages):
            key = self.keys[ordinal]
            transition = ordinal in self.transitions
            ancestry = self.parents.get(key) if key is not None else None
            explicit_parent = (
                key is not None and ancestry is not None and ancestry[0] == "parent"
            )
            parent: tuple[str, int | None] | None
            if key is not None:
                message.native_id = stable_id("claude-message", [thread, key])
                if ancestry is None or ancestry[0] == "missing":
                    parent = previous
                elif ancestry[0] == "root":
                    parent = None
                elif ancestry[0] == "parent":
                    parent_uuid = ancestry[1]
                    assert parent_uuid is not None
                    parent = self._resolve_parent(thread, parent_uuid, first)
                else:
                    raise _Unprovable(
                        f"Claude native message {key} has conflicting ancestry"
                    )
            else:
                parent = previous
            if transition and (
                not explicit_parent
                or parent is None
                or parent[1] is None
                or parent[1] >= ordinal
            ):
                raise _Unprovable(
                    "Claude session transition is not linked to inherited dialogue"
                )
            previous = (message.native_id, ordinal)
            contributions.append((message, parent[0] if parent is not None else None))
        return _reconcile(contributions)

    def _resolve_parent(
        self, thread: str, parent: str, first: dict[str, int]
    ) -> tuple[str, int | None] | None:
        current = parent
        visited: set[str] = set()
        while True:
            if current in first:
                return stable_id("claude-message", [thread, current]), first[current]
            ancestry = self.parents.get(current)
            if ancestry is None:
                return stable_id("claude-message", [thread, current]), None
            if ancestry[0] == "parent":
                next_uuid = ancestry[1]
                assert next_uuid is not None
                if next_uuid in visited:
                    raise _Unprovable("Claude message ancestry contains a cycle")
                visited.add(next_uuid)
                current = next_uuid
                continue
            if ancestry[0] in ("root", "missing"):
                return None
            raise _Unprovable(
                f"Claude native message {current} has conflicting ancestry"
            )


def _narrower(candidate: str | None, kept: str | None, content: str) -> bool:
    def size(projection: str | None) -> int:
        return len(projection) if projection is not None else len(content)

    # Rust compares (size, Option<&str>) with None < Some(_).
    candidate_rank = (size(candidate), 0 if candidate is None else 1, candidate or "")
    kept_rank = (size(kept), 0 if kept is None else 1, kept or "")
    return candidate_rank < kept_rank


def _reconcile(
    contributions: list[tuple[_FoldMessage, str | None]],
) -> list[tuple[_FoldMessage, str | None]]:
    """claude.rs::reconcile_readings for copies all read the current way."""

    nodes: dict[str, dict[str, Any]] = {}
    order: list[str] = []
    for message, parent in contributions:
        message_id = message.native_id
        node = nodes.get(message_id)
        if node is None:
            nodes[message_id] = {
                "message": message,
                "parent": parent,
                "created_at": message.created_at,
            }
            order.append(message_id)
            continue
        previous: _FoldMessage = node["message"]
        differing = None
        if previous.role != message.role:
            differing = "role"
        elif previous.content != message.content:
            differing = "content"
        elif previous.created_at != message.created_at:
            differing = "time"
        elif node["parent"] != parent:
            differing = "parent"
        if differing is not None:
            raise _Unprovable(
                "Claude native message identity has conflicting content or "
                f"ancestry (message {message_id}: {differing} differs "
                "between session files)"
            )
        if _narrower(message.dialogue_text, previous.dialogue_text, message.content):
            previous.dialogue_text = message.dialogue_text
        if not previous.calls and message.calls:
            previous.calls = message.calls
        if not previous.results and message.results:
            previous.results = message.results
        for field in ("model_observed",):
            incoming = getattr(message, field)
            kept = getattr(previous, field)
            if kept is not None and incoming is not None and kept != incoming:
                raise _Unprovable(
                    "Claude native message identity has conflicting model "
                    f"(message {message_id} differs between session files)"
                )
            if kept is None:
                setattr(previous, field, incoming)
    children: dict[str, list[str]] = {}
    ready: list[tuple[tuple[int, int, str], str]] = []

    def ready_key(node: dict[str, Any], message_id: str) -> tuple[int, int, str]:
        created = node["created_at"]
        if created is None:
            return (0, 0, message_id)
        return (1, created, message_id)

    for message_id in order:
        node = nodes[message_id]
        parent = node["parent"]
        if parent is not None and parent in nodes:
            children.setdefault(parent, []).append(message_id)
        else:
            ready.append((ready_key(node, message_id), message_id))
    ready.sort()
    emitted: list[tuple[_FoldMessage, str | None]] = []
    positions: set[str] = set()
    remaining = set(order)
    heap = [(key, message_id) for key, message_id in ready]
    heapq.heapify(heap)
    while heap:
        _, message_id = heapq.heappop(heap)
        node = nodes[message_id]
        parent = node["parent"]
        context_parent = parent if parent in positions else None
        emitted.append((node["message"], context_parent))
        positions.add(message_id)
        remaining.discard(message_id)
        for child in children.get(message_id, []):
            heapq.heappush(heap, (ready_key(nodes[child], child), child))
    if remaining:
        raise _Unprovable("Claude message ancestry contains a cycle")
    return emitted

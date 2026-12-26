"""Chat layer split from models for the 500-line file gate.

One responsibility per module; the entry module imports
the names it uses from here.
"""

from dataclasses import dataclass, field
from typing import Annotated, ClassVar, Self

from pydantic import ConfigDict, Field, TypeAdapter, model_validator

from .models import (
    CHAT_ORIGIN,
    JSON,
    Message,
    StartMode,
    SubagentInfo,
    ToolCall,
    ToolResult,
)
from .provenance import ChatOrigin
from .validation import (
    STRICT,
    Identifier,
    InvalidChat,
    Label,
    Timestamp,
    validated,
)


@dataclass(frozen=True, kw_only=True)
class ChatStart:
    """How the chat began, in the provider's own vocabulary where recorded."""

    __pydantic_config__: ClassVar[ConfigDict] = STRICT

    mode: StartMode = "unknown"
    via: Label | None = None

    @property
    def is_unknown(self) -> bool:
        return self.mode == "unknown" and self.via is None

    def wire(self) -> dict[str, JSON]:
        start = validated(CHAT_START, self)
        record: dict[str, JSON] = {"mode": start.mode}
        if start.via is not None:
            record["via"] = start.via
        return record


@dataclass(kw_only=True)
class ChatInfo:
    """Metadata validated without traversing a chat's full message list."""

    __pydantic_config__: ClassVar[ConfigDict] = STRICT

    id: Identifier
    origin: ChatOrigin | None = None
    title: Label | None = None
    project: Label | None = None
    repository: Label | None = None
    started_at: Annotated[Timestamp | None, Field(serialization_alias="created_at")] = (
        None
    )
    updated_at: Annotated[Timestamp | None, Field(serialization_alias="updated_at")] = (
        None
    )
    parent: Identifier | None = None
    source_session: Identifier | None = None
    main_project: Label | None = None
    ssh_copy: bool = False
    subagent: SubagentInfo | None = None
    started: ChatStart | None = None

    @model_validator(mode="after")
    def parent_is_another_chat(self) -> Self:
        if self.parent == self.id:
            raise ValueError("a chat cannot be its own parent")
        if self.origin is not None and self.origin.continued_from == self.id:
            raise ValueError("a chat cannot continue itself")
        return self

    def metadata(self) -> dict[str, JSON]:
        info = validated(CHAT_INFO, self)
        record: dict[str, JSON] = CHAT_INFO.dump_python(
            info,
            mode="json",
            by_alias=True,
            exclude={
                "parent",
                "origin",
                "source_session",
                "main_project",
                "ssh_copy",
                "subagent",
                "started",
            },
        )
        if info.origin is not None:
            record["origin"] = CHAT_ORIGIN.dump_python(
                info.origin, mode="json", exclude_none=True
            )
        if info.subagent is not None:
            record["subagent"] = info.subagent.wire()
        elif info.parent is not None:
            record["subagent"] = {"parent_chat_id": info.parent}
        if info.source_session is not None:
            record["source_session"] = info.source_session
        if info.main_project is not None:
            record["main_project"] = info.main_project
        if info.ssh_copy:
            record["ssh_copy"] = True
        if info.started is not None and not info.started.is_unknown:
            record["started"] = info.started.wire()
        return record


@dataclass(kw_only=True)
class Chat(ChatInfo):
    """One source chat. ``complete`` on write describes export coverage.

    A complete export may still be a conversation that is actively growing.
    ``parent`` marks a chat explicitly started as a subagent by another chat.
    """

    messages: list[Message | ToolCall | ToolResult] = field(default_factory=list)
    # Internal provenance state, not chat metadata: the serve loop emits
    # ``enrichment`` beside the metadata, and the two origin fields are a
    # reader's adapter selections (codex-store) that the enrichment
    # capture validates and folds into the evidence.
    enrichment: dict[str, JSON] | None = None
    title_origin: dict[str, JSON] | None = None
    timestamp_origins: dict[str, JSON] | None = None
    # Claude ancestry (message id -> retained parent id), computed by
    # the claude reader's reconciliation; the serve loop emits it as
    # the chat's ``lineage``, empty for every other provider.
    lineage: dict[str, JSON] | None = None

    def add(self, message: Message | ToolCall | ToolResult) -> None:
        """Add dialogue or tool activity in the source's stable order."""
        if not isinstance(message, (Message, ToolCall, ToolResult)):
            raise InvalidChat("chat.add needs a Message, ToolCall or ToolResult")
        self.messages.append(message)


CHAT_START = TypeAdapter(ChatStart)
CHAT_INFO = TypeAdapter(ChatInfo)

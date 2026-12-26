"""Typed connector inputs. Times are integer milliseconds since the Unix epoch."""

from dataclasses import dataclass, field
from hashlib import sha256
from typing import Annotated, ClassVar, Literal, Self

from pydantic import ConfigDict, Field, JsonValue, TypeAdapter, model_validator

from .attachments import Attachment
from .provenance import ChatOrigin, Participant
from .validation import (
    SOURCE_KEY,
    STRICT,
    ExecutionTime,
    Identifier,
    InvalidChat,
    Label,
    ModelName,
    Text,
    Timestamp,
    identifier,
    validated,
)

type JSON = JsonValue
type Role = Literal["user", "assistant", "system", "developer", "tool"]
type MessageOrigin = Literal[
    "person", "harness", "notification", "agent", "program", "schedule"
]
type StartMode = Literal["interactive", "headless", "unknown"]


def derive_id(chat: str, source_key: str) -> str:
    """Derive an ID from a stable source key, such as a persistent row key.

    The key must survive edits and distinguish repeated identical messages.
    Text or current display position alone cannot provide those guarantees.
    """
    identifier(chat)
    validated(SOURCE_KEY, source_key)
    digest = sha256()
    for part in (chat, source_key):
        encoded = part.encode()
        digest.update(len(encoded).to_bytes(8, "big"))
        digest.update(encoded)
    return digest.hexdigest()


type DurationSource = Literal["provider", "execution_boundaries", "message_boundaries"]


@dataclass(frozen=True, kw_only=True)
class Execution:
    """A provider's execution measurement for one tool invocation.

    Mirrors ``mash_model::tools::Execution``: every field is optional and
    omitted from the wire record when unset. A duration and its source are
    recorded together or not at all, and a duration claimed to come from
    execution boundaries must agree with them — the same invariants the
    Rust type validates.
    """

    __pydantic_config__: ClassVar[ConfigDict] = STRICT

    status: str | None = None
    duration_ms: ExecutionTime | None = None
    started_at: ExecutionTime | None = None
    completed_at: ExecutionTime | None = None
    duration_source: DurationSource | None = None

    @model_validator(mode="after")
    def duration_matches_source(self) -> Self:
        if (self.duration_ms is None) != (self.duration_source is None):
            raise ValueError("a duration and its source are recorded together")
        if self.duration_source == "message_boundaries":
            raise ValueError("message-boundary durations are derived, never recorded")
        if (
            self.duration_source == "execution_boundaries"
            and self.started_at is not None
            and self.completed_at is not None
            and self.duration_ms != self.completed_at - self.started_at
        ):
            raise ValueError(
                "execution-boundary duration disagrees with its boundaries"
            )
        return self

    def wire(self) -> dict[str, JSON]:
        record: dict[str, JSON] = {}
        if self.status is not None:
            record["status"] = self.status
        if self.duration_ms is not None:
            record["duration_ms"] = self.duration_ms
        if self.started_at is not None:
            record["started_at_ms"] = self.started_at
        if self.completed_at is not None:
            record["completed_at_ms"] = self.completed_at
        if self.duration_source is not None:
            record["duration_source"] = self.duration_source
        return record


@dataclass(frozen=True, kw_only=True)
class ToolCallActivity:
    """One structured tool call carried on a message, in the native shape.

    The built-in readers record a call on the message that made it, with
    the call's text in the message content; this is that record, as
    ``mash_model::tools::ToolCall`` serialises. (The SDK's own
    :class:`ToolCall` is the custom-connector form, which the host folds
    into this shape on ingestion.)
    """

    __pydantic_config__: ClassVar[ConfigDict] = STRICT

    name: str | None = None
    call_id: str | None = None
    input: JSON = None
    # A provider can record an explicit JSON null input, which the Rust
    # `ToolCall` keeps distinct from no input at all (its `opaque`
    # deserialiser makes a present null `Some(Value::Null)`, serialised
    # back out as `"input": null`). `input=None` alone cannot say that,
    # so presence is carried separately.
    input_present: bool = False
    execution: Execution | None = None

    def wire(self) -> dict[str, JSON]:
        record: dict[str, JSON] = {}
        if self.execution is not None:
            record["execution"] = self.execution.wire()
        if self.name is not None:
            record["name"] = self.name
        if self.call_id is not None:
            record["call_id"] = self.call_id
        if self.input is not None or self.input_present:
            record["input"] = self.input
        return record


@dataclass(frozen=True, kw_only=True)
class ToolResultActivity:
    """One structured tool result carried on a message, in the native shape.

    Mirrors ``mash_model::tools::ToolResult``; the result's output text
    stays in the carrying message's content.
    """

    __pydantic_config__: ClassVar[ConfigDict] = STRICT

    call_id: str | None = None
    is_error: bool | None = None
    execution: Execution | None = None

    def wire(self) -> dict[str, JSON]:
        record: dict[str, JSON] = {}
        if self.execution is not None:
            record["execution"] = self.execution.wire()
        if self.call_id is not None:
            record["call_id"] = self.call_id
        if self.is_error is not None:
            record["is_error"] = self.is_error
        return record


@dataclass(frozen=True, kw_only=True)
class Message:
    """Dialogue, with an explicit ID independent of its position.

    ``parent=None`` follows the previous message; ``parent=""`` starts a
    branch root. Another value must name an earlier message in this chat.
    Tool arguments and output belong in ToolCall, never in ``text``.
    """

    # Keep the public dataclass constructors and validate at the write boundary.
    __pydantic_config__: ClassVar[ConfigDict] = STRICT

    id: Identifier
    role: Role
    text: Text
    at: Timestamp | None = None
    parent: Identifier | Literal[""] | None = None
    model: ModelName | None = None
    model_requested: ModelName | None = None
    dialogue_text: Text | None = None
    origin: MessageOrigin | None = None
    attachments: Annotated[list[Attachment], Field(max_length=32)] = field(
        default_factory=list
    )
    participant: Participant | None = None
    source_message_id: Identifier | None = None
    tool_calls: Annotated[list[ToolCallActivity], Field(max_length=1024)] = field(
        default_factory=list
    )
    tool_results: Annotated[list[ToolResultActivity], Field(max_length=1024)] = field(
        default_factory=list
    )

    def records(self) -> list[dict[str, JSON]]:
        message = validated(MESSAGE, self)
        tools: dict[str, JSON] = {}
        if message.model is not None or message.model_requested is not None:
            attribution: dict[str, JSON] = {}
            if message.model is not None:
                attribution["observed"] = message.model
            if message.model_requested is not None:
                attribution["requested"] = message.model_requested
            tools["model"] = attribution
        if message.tool_calls:
            tools["tool_calls"] = [call.wire() for call in message.tool_calls]
        if message.tool_results:
            tools["tool_results"] = [result.wire() for result in message.tool_results]
        record = _record(
            message.id,
            message.parent,
            message.role,
            message.text,
            message.at,
            tools,
        )
        if message.dialogue_text is not None:
            record["dialogue_text"] = message.dialogue_text
        if message.origin is not None and message.origin != "person":
            record["origin"] = message.origin
        if message.attachments:
            record["attachments"] = ATTACHMENTS.dump_python(
                message.attachments, mode="json", exclude_none=True
            )
        source: dict[str, JSON] = {}
        if message.participant is not None:
            source["participant"] = PARTICIPANT.dump_python(
                message.participant, mode="json", exclude_none=True
            )
        if message.source_message_id is not None:
            source["source_message_id"] = message.source_message_id
        if source:
            record["source"] = source
        return [record]


@dataclass(frozen=True, kw_only=True)
class ToolCall:
    """A tool invocation and optional result, kept outside searchable dialogue.

    ``id`` is the stable call ID. The writer reserves ``id:call`` and
    ``id:result`` as message IDs. None means no result was recorded yet.
    """

    __pydantic_config__: ClassVar[ConfigDict] = STRICT

    id: Identifier
    name: Identifier
    arguments: JSON
    result: Text | None = None
    at: Timestamp | None = None
    parent: Identifier | Literal[""] | None = None
    is_error: bool | None = None
    duration_ms: ExecutionTime | None = None
    started_at: ExecutionTime | None = None
    completed_at: ExecutionTime | None = None

    @model_validator(mode="after")
    def execution_order(self) -> Self:
        if (
            self.started_at is not None
            and self.completed_at is not None
            and self.completed_at < self.started_at
        ):
            raise ValueError("completion precedes start")
        return self

    def records(self) -> list[dict[str, JSON]]:
        tool = validated(TOOL_CALL, self)
        call_id = f"{tool.id}:call"
        execution: dict[str, JSON] = {}
        for field_name, value in (
            ("started_at_ms", tool.started_at),
            ("completed_at_ms", tool.completed_at),
        ):
            if value is not None:
                execution[field_name] = value
        if tool.duration_ms is not None:
            execution.update(duration_ms=tool.duration_ms, duration_source="provider")
        elif tool.started_at is not None and tool.completed_at is not None:
            execution.update(
                duration_ms=tool.completed_at - tool.started_at,
                duration_source="execution_boundaries",
            )
        request: dict[str, JSON] = {
            "call_id": tool.id,
            "name": tool.name,
            "input": tool.arguments,
        }
        if execution and tool.result is None:
            request["execution"] = execution
        call = _record(
            call_id,
            tool.parent,
            "assistant",
            "",
            tool.at,
            {"tool_calls": [request]},
        )
        call["dialogue_text"] = ""
        records = [call]
        if tool.result is not None:
            result = ToolResult(
                id=f"{tool.id}:result",
                call_id=tool.id,
                text=tool.result,
                at=tool.at,
                parent=call_id,
                is_error=tool.is_error,
            ).records()[0]
            if execution:
                result["tools"] = {
                    "tool_results": [
                        {
                            "call_id": tool.id,
                            "is_error": tool.is_error,
                            "execution": execution,
                        }
                    ]
                }
            records.append(result)
        return records


@dataclass(frozen=True, kw_only=True)
class ToolResult:
    """A separately recorded result, in its actual source order and time.

    ``id`` identifies this result message; ``call_id`` identifies its invocation.
    Leave the corresponding ToolCall's ``result`` unset to avoid recording twice.
    """

    __pydantic_config__: ClassVar[ConfigDict] = STRICT

    id: Identifier
    call_id: Identifier
    text: Text
    at: Timestamp | None = None
    parent: Identifier | Literal[""] | None = None
    is_error: bool | None = None

    def records(self) -> list[dict[str, JSON]]:
        result = validated(TOOL_RESULT, self)
        record = _record(
            result.id,
            result.parent,
            "tool",
            result.text,
            result.at,
            {
                "tool_results": [
                    {"call_id": result.call_id, "is_error": result.is_error}
                ]
            },
        )
        record["dialogue_text"] = ""
        return [record]


def _record(
    identity: str,
    parent: str | None,
    role: str,
    text: str,
    at: int | None,
    tools: dict[str, JSON],
) -> dict[str, JSON]:
    identifier(identity)
    context: dict[str, JSON] = {"kind": "linear"}
    if parent == "":
        context = {"kind": "root"}
    elif parent is not None:
        identifier(parent)
        context = {"kind": "parent", "id": parent}
    return {
        "id": identity,
        "ordinal": 0,
        "context": context,
        "role": role,
        "content": text,
        "dialogue_text": None,
        "created_at": at,
        "tools": tools,
    }


@dataclass(frozen=True, kw_only=True)
class SubagentInfo:
    """What the agent recorded about a chat it started for part of a task."""

    __pydantic_config__: ClassVar[ConfigDict] = STRICT

    parent: Identifier | None = None
    label: Label | None = None
    role: Label | None = None
    depth: Annotated[int | None, Field(ge=0, lt=2**32)] = None
    finished: bool | None = None
    spawn_call_id: Identifier | None = None

    def wire(self) -> dict[str, JSON]:
        info = validated(SUBAGENT_INFO, self)
        record: dict[str, JSON] = {}
        if info.parent is not None:
            record["parent_chat_id"] = info.parent
        if info.label is not None:
            record["label"] = info.label
        if info.role is not None:
            record["role"] = info.role
        if info.depth is not None:
            record["depth"] = info.depth
        if info.finished is not None:
            record["finished"] = info.finished
        if info.spawn_call_id is not None:
            record["spawn_call_id"] = info.spawn_call_id
        return record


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

    def add(self, message: Message | ToolCall | ToolResult) -> None:
        """Add dialogue or tool activity in the source's stable order."""
        if not isinstance(message, (Message, ToolCall, ToolResult)):
            raise InvalidChat("chat.add needs a Message, ToolCall or ToolResult")
        self.messages.append(message)


MESSAGE = TypeAdapter(Message)
ATTACHMENTS = TypeAdapter(list[Attachment])
CHAT_ORIGIN = TypeAdapter(ChatOrigin)
PARTICIPANT = TypeAdapter(Participant)
TOOL_CALL = TypeAdapter(ToolCall)
TOOL_RESULT = TypeAdapter(ToolResult)
SUBAGENT_INFO = TypeAdapter(SubagentInfo)
CHAT_START = TypeAdapter(ChatStart)
CHAT_INFO = TypeAdapter(ChatInfo)

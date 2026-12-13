"""Typed exporter inputs. Times are integer milliseconds since the Unix epoch."""

from dataclasses import dataclass, field
from hashlib import sha256
from typing import Literal

type JSON = None | bool | int | float | str | list[JSON] | dict[str, JSON]
type Role = Literal["user", "assistant", "system", "developer"]

MAX_MESSAGES = 100_000
MAX_BYTES = 256 * 1024 * 1024
MAX_MESSAGE_BYTES = 4 * 1024 * 1024


class InvalidChat(ValueError):
    """The supplied history cannot be written without losing its meaning."""


def identifier(value: str) -> None:
    if (
        not isinstance(value, str)
        or not value.strip()
        or len(value.encode()) > 256
        or any(ord(char) < 32 or 127 <= ord(char) <= 159 for char in value)
    ):
        raise InvalidChat(
            "identifiers need 1–256 UTF-8 bytes and no control characters"
        )


def timestamp(value: int | None) -> None:
    if value is not None and (type(value) is not int or not -(2**63) <= value < 2**63):
        raise InvalidChat("timestamps must be signed 64-bit Unix milliseconds")


def label(value: str | None) -> None:
    if value is not None and (
        not isinstance(value, str) or len(value.encode()) > 4096 or "\0" in value
    ):
        raise InvalidChat("chat metadata needs at most 4096 UTF-8 bytes and no NUL")


def derive_id(chat: str, source_key: str) -> str:
    """Derive an ID from a stable source key, such as a persistent row key.

    The key must survive edits and distinguish repeated identical messages.
    Text or current display position alone cannot provide those guarantees.
    """
    identifier(chat)
    if not isinstance(source_key, str) or not source_key:
        raise InvalidChat("derive_id needs a stable, nonempty source key")
    digest = sha256()
    for part in (chat, source_key):
        encoded = part.encode()
        digest.update(len(encoded).to_bytes(8, "big"))
        digest.update(encoded)
    return digest.hexdigest()


@dataclass(frozen=True, kw_only=True)
class Message:
    """Dialogue, with an explicit ID independent of its position.

    ``parent=None`` follows the previous message; ``parent=""`` starts a
    branch root. Another value must name an earlier message in this chat.
    Tool arguments and output belong in ToolCall, never in ``text``.
    """

    id: str
    role: Role
    text: str
    at: int | None = None
    parent: str | None = None
    model: str | None = None

    def records(self) -> list[dict[str, JSON]]:
        if self.role not in ("user", "assistant", "system", "developer"):
            raise InvalidChat(f"message {self.id}: unsupported dialogue role")
        tools: dict[str, JSON] = {}
        if self.model is not None:
            label(self.model)
            if not self.model or any(char.isspace() for char in self.model):
                raise InvalidChat(f"message {self.id}: invalid model name")
            tools["model"] = {"observed": self.model}
        return [_record(self.id, self.parent, self.role, self.text, self.at, tools)]


@dataclass(frozen=True, kw_only=True)
class ToolCall:
    """A tool invocation and optional result, kept outside searchable dialogue.

    ``id`` is the stable call ID. The writer reserves ``id:call`` and
    ``id:result`` as message IDs. None means no result was recorded yet.
    """

    id: str
    name: str
    arguments: JSON
    result: str | None = None
    at: int | None = None
    parent: str | None = None
    is_error: bool | None = None
    duration_ms: int | None = None
    started_at: int | None = None
    completed_at: int | None = None

    def records(self) -> list[dict[str, JSON]]:
        identifier(self.id)
        identifier(self.name)
        if self.is_error is not None and type(self.is_error) is not bool:
            raise InvalidChat(f"tool {self.id}: is_error must be a boolean")
        call_id = f"{self.id}:call"
        execution: dict[str, JSON] = {}
        for field_name, value in (
            ("started_at_ms", self.started_at),
            ("completed_at_ms", self.completed_at),
        ):
            timestamp(value)
            if value is not None:
                if value < 0:
                    raise InvalidChat(
                        f"tool {self.id}: execution times must be nonnegative"
                    )
                execution[field_name] = value
        if (
            self.started_at is not None
            and self.completed_at is not None
            and self.completed_at < self.started_at
        ):
            raise InvalidChat(f"tool {self.id}: completion precedes start")
        if self.duration_ms is not None:
            if type(self.duration_ms) is not int or not 0 <= self.duration_ms < 2**63:
                raise InvalidChat(f"tool {self.id}: invalid duration_ms")
            execution.update(duration_ms=self.duration_ms, duration_source="provider")
        elif self.started_at is not None and self.completed_at is not None:
            execution.update(
                duration_ms=self.completed_at - self.started_at,
                duration_source="execution_boundaries",
            )
        request: dict[str, JSON] = {
            "call_id": self.id,
            "name": self.name,
            "input": self.arguments,
        }
        if execution and self.result is None:
            request["execution"] = execution
        call = _record(
            call_id,
            self.parent,
            "assistant",
            "",
            self.at,
            {"tool_calls": [request]},
        )
        call["dialogue_text"] = ""
        records = [call]
        if self.result is not None:
            result = _record(
                f"{self.id}:result",
                call_id,
                "tool",
                self.result,
                self.at,
                {
                    "tool_results": [
                        {
                            "call_id": self.id,
                            "is_error": self.is_error,
                        }
                    ]
                },
            )
            result["dialogue_text"] = ""
            if execution:
                result["tools"] = {
                    "tool_results": [
                        {
                            "call_id": self.id,
                            "is_error": self.is_error,
                            "execution": execution,
                        }
                    ]
                }
            records.append(result)
        return records


def _record(
    identity: str,
    parent: str | None,
    role: str,
    text: str,
    at: int | None,
    tools: dict[str, JSON],
) -> dict[str, JSON]:
    identifier(identity)
    timestamp(at)
    if not isinstance(text, str) or len(text.encode()) > MAX_MESSAGE_BYTES:
        raise InvalidChat(f"message {identity}: text exceeds 4 MiB")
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


@dataclass(kw_only=True)
class Chat:
    """One source chat. ``complete`` on write describes export coverage.

    A complete export may still be a conversation that is actively growing.
    ``parent`` marks a chat explicitly started as a subagent by another chat.
    """

    id: str
    title: str | None = None
    project: str | None = None
    repository: str | None = None
    started_at: int | None = None
    updated_at: int | None = None
    parent: str | None = None
    messages: list[Message | ToolCall] = field(default_factory=list)

    def add(self, message: Message | ToolCall) -> None:
        """Add dialogue or a tool call in the source's stable order."""
        if not isinstance(message, (Message, ToolCall)):
            raise InvalidChat("chat.add needs a Message or ToolCall")
        self.messages.append(message)

    def metadata(self) -> dict[str, JSON]:
        identifier(self.id)
        for value in (self.title, self.project, self.repository):
            label(value)
        timestamp(self.started_at)
        timestamp(self.updated_at)
        record: dict[str, JSON] = {
            "id": self.id,
            "title": self.title,
            "project": self.project,
            "repository": self.repository,
            "created_at": self.started_at,
            "updated_at": self.updated_at,
        }
        if self.parent is not None:
            identifier(self.parent)
            if self.parent == self.id:
                raise InvalidChat("a chat cannot be its own parent")
            record["subagent"] = {"parent_chat_id": self.parent}
        return record

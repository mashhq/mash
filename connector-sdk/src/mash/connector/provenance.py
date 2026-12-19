"""Optional source facts for exported agent conversations."""

from dataclasses import dataclass
from typing import ClassVar, Literal

from pydantic import ConfigDict

from .validation import STRICT, Identifier, Label


@dataclass(frozen=True, kw_only=True)
class ChatOrigin:
    """The chat's recorded delivery context, not a source Mash will fetch."""

    __pydantic_config__: ClassVar[ConfigDict] = STRICT

    platform: Identifier
    conversation: Literal["direct", "group", "channel", "thread"] | None = None
    workspace_id: Identifier | None = None
    channel_id: Identifier | None = None
    thread_id: Identifier | None = None
    continued_from: Identifier | None = None


@dataclass(frozen=True, kw_only=True)
class Participant:
    """A participant named by the source for this particular message."""

    __pydantic_config__: ClassVar[ConfigDict] = STRICT

    id: Identifier
    name: Label | None = None

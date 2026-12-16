"""The process contract for question patterns and saved questions."""

from typing import Annotated, Any, Literal

from pydantic import Field

from ..models import Record

MAX_ITEMS = 600
MAX_TEXT = 2000
Handle = Annotated[str, Field(pattern=r"^[a-z][a-z0-9]{0,15}$")]
Digest = Annotated[str, Field(pattern=r"^[0-9a-f]{64}$")]


class PatternItem(Record):
    """One phrase an earlier step found, in the order its chat went."""

    handle: Handle
    text: Annotated[str, Field(max_length=MAX_TEXT)]
    chat: Annotated[str, Field(min_length=1, max_length=512)]


class PatternsRequest(Record):
    operation: Literal["question_patterns"]
    kind: Literal["group", "sequence"]
    items: Annotated[list[PatternItem], Field(max_length=MAX_ITEMS)]
    # A sequence's steps lead to an item holding any of these words.
    anchor: Annotated[
        list[Annotated[str, Field(min_length=2, max_length=40)]],
        Field(max_length=12),
    ] = []


class PatternGroup(Record):
    label: str
    items: list[Handle]
    chats: int


class PatternSequence(Record):
    steps: list[str]
    example: list[Handle]
    chats: int


class PatternsResult(Record):
    groups: list[PatternGroup]
    patterns: list[PatternSequence]
    # Chats whose items matched the anchor; zero without one.
    anchored_chats: int = 0


class SavedMethod(Record):
    """A saved question: the method that answers it, never an answer."""

    format_version: Literal[1] = 1
    id: Annotated[str, Field(pattern=r"^[0-9a-f]{32}$")]
    phrasings: Annotated[
        list[Annotated[str, Field(min_length=1, max_length=500)]],
        Field(min_length=1, max_length=7),
    ]
    phrasing_digests: Annotated[list[Digest], Field(min_length=1, max_length=7)]
    interpretation: Annotated[str, Field(min_length=1, max_length=300)]
    # The plan's steps as the host checked them; kept, never interpreted.
    steps: Annotated[list[dict[str, Any]], Field(min_length=1, max_length=10)]
    shape: Digest
    saved_at: str
    saved_by: Literal["person", "agent"]


class ListMethods(Record):
    action: Literal["list"]


class SaveMethod(Record):
    action: Literal["save"]
    method: SavedMethod


class DeleteMethod(Record):
    action: Literal["delete"]
    id: Annotated[str, Field(pattern=r"^[0-9a-f]{32}$")]


class FindMethod(Record):
    action: Literal["find"]
    phrasing_digest: Digest


class MethodsRequest(Record):
    operation: Literal["question_methods"]
    request: Annotated[
        ListMethods | SaveMethod | DeleteMethod | FindMethod,
        Field(discriminator="action"),
    ]


class MethodsResult(Record):
    methods: list[SavedMethod]

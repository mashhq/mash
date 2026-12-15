"""The process contract for question patterns and kept answers."""

from typing import Annotated, Any, Literal

from pydantic import Field

from ..models import ChatRef, Record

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


class RecordRef(Record):
    source_id: str
    record_id: str


class SavedAnswer(Record):
    format_version: Literal[1] = 1
    key: Digest
    question_digest: Digest
    scope_digest: Digest
    plan_digest: Digest
    source_revision: str | None
    saved_at: str
    chats: Annotated[list[ChatRef], Field(max_length=10_000)]
    records: Annotated[list[RecordRef], Field(max_length=10_000)]
    # The answer as the host made and checked it; kept, never interpreted.
    answer: dict[str, Any]


class GetAnswer(Record):
    action: Literal["get"]
    key: Digest


class SaveAnswer(Record):
    action: Literal["save"]
    saved: SavedAnswer


class FindAnswers(Record):
    action: Literal["find"]
    question_digest: Digest
    scope_digest: Digest


class AnswersRequest(Record):
    operation: Literal["question_answers"]
    request: Annotated[
        GetAnswer | SaveAnswer | FindAnswers, Field(discriminator="action")
    ]


class AnswersResult(Record):
    answers: list[SavedAnswer]

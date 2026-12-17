"""Reusable question wording; answering belongs to the calling agent."""

from typing import Annotated, Literal

from pydantic import ConfigDict, Field, field_validator, model_validator

from ..models import Record

QuestionId = Annotated[str, Field(pattern=r"^[0-9a-f]{32}$")]
Phrasing = Annotated[str, Field(min_length=1, max_length=500)]


class SavedQuestion(Record):
    format_version: Literal[1] = 1
    id: QuestionId
    phrasings: Annotated[list[Phrasing], Field(min_length=1, max_length=7)]
    saved_at: str
    saved_by: Literal["person", "agent"]

    @model_validator(mode="before")
    @classmethod
    def discard_retired_method(cls, value: object) -> object:
        # Read old files without retaining execution instructions or rewriting
        # them. IDs and every original phrasing survive.
        if isinstance(value, dict):
            retired = {"phrasing_digests", "interpretation", "steps", "shape"}
            return {key: item for key, item in value.items() if key not in retired}
        return value

    @field_validator("phrasings")
    @classmethod
    def nonblank(cls, values: list[str]) -> list[str]:
        if any(not value.strip() for value in values):
            raise ValueError("Write the question.")
        return values


class ListQuestions(Record):
    action: Literal["list"]


class SaveQuestion(Record):
    action: Literal["save"]
    question: SavedQuestion


class DeleteQuestion(Record):
    action: Literal["delete"]
    id: QuestionId


class QuestionsRequest(Record):
    operation: Literal["saved_questions"]
    request: Annotated[
        ListQuestions | SaveQuestion | DeleteQuestion, Field(discriminator="action")
    ]


class QuestionsResult(Record):
    questions: list[SavedQuestion]


class RetiredQuestionsRequest(Record):
    """Older clients get upgrade guidance; their plan payload is discarded."""

    model_config = ConfigDict(extra="ignore")
    operation: Literal["question_methods", "question_patterns"]

"""Typed predicates and grouping expressions for service-side analytics."""

from __future__ import annotations

from typing import Annotated, Literal
from zoneinfo import ZoneInfo, ZoneInfoNotFoundError

from pydantic import Field, field_validator

from .models import Record, Scalar, validate_parameters

Name = Annotated[str, Field(min_length=1)]
ComparisonOp = Literal["eq", "ne", "lt", "lte", "gt", "gte"]
TimeBucket = Literal["day", "week", "month"]


class Comparison(Record):
    op: ComparisonOp
    field: Name
    value: Scalar

    @field_validator("value")
    @classmethod
    def scalar(cls, value: Scalar) -> Scalar:
        return validate_parameters({"value": value})["value"]


class Membership(Record):
    op: Literal["in", "not_in"]
    field: Name
    values: list[Scalar]

    @field_validator("values")
    @classmethod
    def scalars(cls, values: list[Scalar]) -> list[Scalar]:
        validate_parameters({str(index): value for index, value in enumerate(values)})
        return values


class NullCheck(Record):
    op: Literal["is_null", "is_not_null"]
    field: Name


class Contains(Record):
    op: Literal["contains"] = "contains"
    field: Name
    value: str
    case_sensitive: bool = False


class Junction(Record):
    op: Literal["and", "or"]
    filters: list[Filter]


class Negation(Record):
    op: Literal["not"] = "not"
    filter: Filter


Filter = Annotated[
    Comparison | Membership | NullCheck | Contains | Junction | Negation,
    Field(discriminator="op"),
]
Junction.model_rebuild()
Negation.model_rebuild()


def all_of(*filters: Filter) -> Junction:
    """Require every supplied predicate."""
    return Junction(op="and", filters=list(filters))


def any_of(*filters: Filter) -> Junction:
    """Require at least one supplied predicate."""
    return Junction(op="or", filters=list(filters))


def negate(predicate: Filter) -> Negation:
    return Negation(filter=predicate)


class TimeDimension(Record):
    kind: Literal["time"] = "time"
    field: Name
    bucket: TimeBucket
    timezone: str = "UTC"
    alias: Name

    @field_validator("timezone")
    @classmethod
    def known_timezone(cls, value: str) -> str:
        try:
            ZoneInfo(value)
        except (ValueError, ZoneInfoNotFoundError) as error:
            raise ValueError("Time buckets require an IANA time zone.") from error
        return value


class DurationDimension(Record):
    kind: Literal["duration"] = "duration"
    field: Name
    boundaries: Annotated[
        list[Annotated[int, Field(ge=0, lt=2**31)]], Field(min_length=2, max_length=32)
    ]
    alias: Name

    @field_validator("boundaries")
    @classmethod
    def increasing(cls, values: list[int]) -> list[int]:
        if values[0] != 0 or any(
            left >= right for left, right in zip(values, values[1:], strict=False)
        ):
            raise ValueError("Duration boundaries must start at zero and increase.")
        return values


Dimension = (
    str | Annotated[TimeDimension | DurationDimension, Field(discriminator="kind")]
)


class AliasExpression(Record):
    op: Literal["alias"] = "alias"
    name: Name


class TotalExpression(Record):
    op: Literal["total"] = "total"
    name: Name


class LiteralExpression(Record):
    op: Literal["literal"] = "literal"
    value: int | float

    @field_validator("value")
    @classmethod
    def scalar(cls, value: int | float) -> int | float:
        validate_parameters({"value": value})
        return value


class BinaryExpression(Record):
    op: Literal["add", "subtract", "multiply", "divide"]
    left: Arithmetic
    right: Arithmetic


Arithmetic = Annotated[
    AliasExpression | TotalExpression | LiteralExpression | BinaryExpression,
    Field(discriminator="op"),
]
BinaryExpression.model_rebuild()

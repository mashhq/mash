"""Generate the process contract directly from the validated Python models."""

import sys
from typing import Annotated, Literal

import orjson
from pydantic import Field, TypeAdapter

from .models import Failure, Record, Request
from .reports.models import ReportRequest, ReportResponse
from .result import QueryResult
from .schema import Schema


class QuerySuccess(Record):
    ok: Literal[True] = True
    result: QueryResult


class SchemaSuccess(Record):
    ok: Literal[True] = True
    result: Schema


class ReportSuccess(Record):
    ok: Literal[True] = True
    result: ReportResponse


ProcessRequest = Annotated[Request | ReportRequest, Field(discriminator="operation")]
Response = QuerySuccess | SchemaSuccess | ReportSuccess | Failure


def schemas() -> dict:
    return {
        "request": TypeAdapter(ProcessRequest).json_schema(),
        "response": TypeAdapter(Response).json_schema(),
    }


if __name__ == "__main__":
    sys.stdout.buffer.write(orjson.dumps(schemas(), option=orjson.OPT_INDENT_2) + b"\n")

"""Generate the process contract directly from the validated Python models."""

import sys
from typing import Literal

import orjson
from pydantic import TypeAdapter

from .models import Failure, Record, Request
from .result import QueryResult
from .schema import Schema


class QuerySuccess(Record):
    ok: Literal[True] = True
    result: QueryResult


class SchemaSuccess(Record):
    ok: Literal[True] = True
    result: Schema


Response = QuerySuccess | SchemaSuccess | Failure


def schemas() -> dict:
    return {
        "request": TypeAdapter(Request).json_schema(),
        "response": TypeAdapter(Response).json_schema(),
    }


if __name__ == "__main__":
    sys.stdout.buffer.write(orjson.dumps(schemas(), option=orjson.OPT_INDENT_2) + b"\n")

"""Generate the process contract directly from the validated Python models."""

import sys
from typing import Annotated, Literal

import orjson
from pydantic import Field, TypeAdapter

from .analysis.models import AnalysisRequest
from .analysis.results import AnalysisResult
from .models import Failure, ReadPlan, Record, Request
from .reports.models import ReportInspectRequest, ReportRequest, ReportResponse
from .result import QueryResult
from .schema import Schema


class QuerySuccess(Record):
    ok: Literal[True] = True
    result: QueryResult


class SchemaSuccess(Record):
    ok: Literal[True] = True
    result: Schema


class PlanSuccess(Record):
    ok: Literal[True] = True
    result: ReadPlan


class ReportSuccess(Record):
    ok: Literal[True] = True
    result: ReportResponse


class AnalysisSuccess(Record):
    ok: Literal[True] = True
    result: AnalysisResult


ProcessRequest = Annotated[
    Request | ReportRequest | ReportInspectRequest | AnalysisRequest,
    Field(discriminator="operation"),
]
Response = (
    QuerySuccess
    | SchemaSuccess
    | PlanSuccess
    | ReportSuccess
    | AnalysisSuccess
    | Failure
)


def schemas() -> dict:
    return {
        "request": TypeAdapter(ProcessRequest).json_schema(),
        "response": TypeAdapter(Response).json_schema(),
    }


if __name__ == "__main__":
    sys.stdout.buffer.write(orjson.dumps(schemas(), option=orjson.OPT_INDENT_2) + b"\n")

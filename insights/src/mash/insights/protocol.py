"""Generate the process contract directly from the validated Python models."""

import sys
from typing import Annotated, Literal

import orjson
from pydantic import Field, TypeAdapter

from .analysis.models import AnalysisRequest
from .analysis.results import AnalysisResult
from .models import ChartSpec, Failure, Limits, Record, SchemaRequest
from .questions.models import (
    AnswersRequest,
    AnswersResult,
    PatternsRequest,
    PatternsResult,
)
from .reflection.writeup_models import (
    ReflectionFactsRequest,
    ReflectionForgetRequest,
    ReflectionForgetResult,
    ReflectionPromptsRequest,
    ReflectionPromptsResult,
    ReflectionRequest,
    ReflectionResult,
)
from .reports.document_lookup import LookupRequest, LookupResult
from .reports.document_read import DocumentRead, ReadDocument
from .reports.document_service import DocumentRequest, DocumentResponse
from .reports.models import ReportInspectRequest, ReportRequest, ReportResponse
from .reports.section_service import SectionRequest
from .reports.section_store import SectionResult
from .result import QueryResult
from .schema import Schema


class QuerySuccess(Record):
    ok: Literal[True] = True
    result: QueryResult


class SchemaSuccess(Record):
    ok: Literal[True] = True
    result: Schema


class ChartRequest(Record):
    operation: Literal["chart"]
    result: QueryResult
    chart: ChartSpec
    limits: Limits = Field(default_factory=Limits)


class ReportSuccess(Record):
    ok: Literal[True] = True
    result: ReportResponse


class AnalysisSuccess(Record):
    ok: Literal[True] = True
    result: AnalysisResult


class DocumentSuccess(Record):
    ok: Literal[True] = True
    result: DocumentResponse


class SectionSuccess(Record):
    ok: Literal[True] = True
    result: SectionResult | None


class DocumentReadSuccess(Record):
    ok: Literal[True] = True
    result: DocumentRead


class LookupSuccess(Record):
    ok: Literal[True] = True
    result: LookupResult


class ReflectionSuccess(Record):
    ok: Literal[True] = True
    result: ReflectionResult


class ReflectionFactsSuccess(Record):
    """The kept reflection, or null when the period must be read again."""

    ok: Literal[True] = True
    result: ReflectionResult | None


class ReflectionPromptsSuccess(Record):
    ok: Literal[True] = True
    result: ReflectionPromptsResult


class ReflectionForgetSuccess(Record):
    ok: Literal[True] = True
    result: ReflectionForgetResult


class PatternsSuccess(Record):
    ok: Literal[True] = True
    result: PatternsResult


class AnswersSuccess(Record):
    ok: Literal[True] = True
    result: AnswersResult


ProcessRequest = Annotated[
    SchemaRequest
    | ChartRequest
    | ReportRequest
    | ReportInspectRequest
    | DocumentRequest
    | SectionRequest
    | ReadDocument
    | LookupRequest
    | AnalysisRequest
    | ReflectionRequest
    | ReflectionFactsRequest
    | ReflectionPromptsRequest
    | ReflectionForgetRequest
    | PatternsRequest
    | AnswersRequest,
    Field(discriminator="operation"),
]
Response = (
    QuerySuccess
    | SchemaSuccess
    | ReportSuccess
    | DocumentSuccess
    | SectionSuccess
    | DocumentReadSuccess
    | LookupSuccess
    | AnalysisSuccess
    | ReflectionSuccess
    | ReflectionFactsSuccess
    | ReflectionPromptsSuccess
    | ReflectionForgetSuccess
    | PatternsSuccess
    | AnswersSuccess
    | Failure
)


def schemas() -> dict:
    return {
        "request": TypeAdapter(ProcessRequest).json_schema(),
        "response": TypeAdapter(Response).json_schema(),
    }


if __name__ == "__main__":
    sys.stdout.buffer.write(orjson.dumps(schemas(), option=orjson.OPT_INDENT_2) + b"\n")

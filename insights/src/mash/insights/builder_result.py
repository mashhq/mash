"""Builder response metadata kept separate from chart and SQL result records."""

from __future__ import annotations

from typing import Annotated, Literal

from pydantic import Field, PrivateAttr

from .builder_models import Advice, BuilderSpec
from .models import ChartSpec, Record
from .result import QueryResult


class Timing(Record):
    """Server milliseconds, including bounded execution and response preparation.

    Queue measures analytical admission. Database includes connection acquisition,
    preparation, decoding and transaction cleanup. Total includes compilation.
    """

    queue: Annotated[float, Field(ge=0)]
    database: Annotated[float, Field(ge=0)]
    total: Annotated[float, Field(ge=0)]


class BuilderMetadata(Record):
    version: Literal[1]
    timing_ms: Timing
    advice: list[Advice]


class BuilderResponse(BuilderMetadata):
    result: QueryResult


class BuilderQueryRequest(Record):
    operation: Literal["builder_query"] = "builder_query"
    request: BuilderSpec
    chart: ChartSpec | None = None


class BuilderResult(QueryResult):
    """Ordinary query rows and charts with separately accessible builder metadata.

    Serialization retains the QueryResult contract used by chart and report
    consumers. Builder-specific metadata is available through ``metadata``.
    """

    _metadata: BuilderMetadata = PrivateAttr()

    @property
    def metadata(self) -> BuilderMetadata:
        return self._metadata.model_copy(deep=True)

    @classmethod
    def from_response(cls, response: BuilderResponse) -> BuilderResult:
        result = cls.model_validate(response.result.model_dump())
        result._metadata = BuilderMetadata(
            version=response.version,
            timing_ms=response.timing_ms.model_copy(deep=True),
            advice=[advice.model_copy(deep=True) for advice in response.advice],
        )
        return result

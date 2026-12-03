"""One JSON request per process; no shell, database path or provider inputs."""

import sys

import duckdb
import orjson
from pydantic import TypeAdapter, ValidationError

from .chart import Chart
from .errors import AnalyticsError
from .models import Error, Failure, QueryRequest, Request
from .schema import describe_schema
from .sdk import connect

MAX_INPUT_BYTES = 257 * 1024 * 1024
REQUEST = TypeAdapter(Request)


def execute(request: Request) -> dict:
    if not isinstance(request, QueryRequest):
        return {"ok": True, "result": describe_schema().model_dump()}
    with connect(snapshot=request.snapshot) as session:
        result = session.sql(request.sql, request.parameters, limits=request.limits)
        if request.chart is not None:
            Chart(result, request.chart)
            result.visualization = request.chart
        return {"ok": True, "result": result.model_dump()}


def main() -> None:
    try:
        raw = sys.stdin.buffer.read(MAX_INPUT_BYTES + 1)
        if len(raw) > MAX_INPUT_BYTES:
            raise AnalyticsError("input_too_large", "Request exceeds 257 MiB.")
        request = REQUEST.validate_json(raw)
        response = execute(request)
    except ValidationError:
        response = Failure(
            error=Error(
                code="invalid_request",
                message="Request does not match the analytical protocol.",
            )
        ).model_dump()
    except AnalyticsError as error:
        response = Failure(
            error=Error(code=error.code, message=str(error))
        ).model_dump()
    except (duckdb.Error, OverflowError, ValueError):
        response = Failure(
            error=Error(
                code="invalid_snapshot", message="Unable to load the silver snapshot."
            )
        ).model_dump()
    sys.stdout.buffer.write(orjson.dumps(response) + b"\n")


if __name__ == "__main__":
    main()

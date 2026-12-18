"""One isolated analytical fit with bounded input and a typed output."""

import sys

import orjson
from pydantic import ValidationError

from ..errors import AnalyticsError
from ..models import Error, Failure
from .models import AnalysisPreview, AnalysisRequest
from .results import AnalysisResult
from .selection import prepare


def execute(request: AnalysisRequest) -> AnalysisResult:
    request.request.refuse_retired_topic_model()
    prepared = prepare(request.dataset, request.request)
    if request.request.action == "prepare":
        return prepared
    if request.request.action == "preview":
        return AnalysisPreview(
            **prepared.model_dump(
                exclude={"kind", "units", "guidance", "acknowledgement_excluded"}
            )
        )
    from .fit import clusters, topics

    result = (
        topics(prepared, request.request, request.embedding_batch)
        if request.request.action == "topics"
        else clusters(prepared, request.request, request.embedding_batch)
    )
    if (
        len(orjson.dumps(result.model_dump(mode="json")))
        > request.request.limits.max_response_bytes
    ):
        raise AnalyticsError(
            "result_too_large",
            "Analysis exceeds the response budget. "
            "Narrow the selection or explicitly sample fewer units.",
        )
    return result


def main() -> None:
    try:
        raw = sys.stdin.buffer.read(257 * 1024 * 1024 + 1)
        if len(raw) > 257 * 1024 * 1024:
            raise AnalyticsError("input_too_large", "Analysis exceeds 257 MiB.")
        result = execute(AnalysisRequest.model_validate_json(raw))
        response = {"ok": True, "result": result.model_dump(mode="json")}
    except AnalyticsError as error:
        response = Failure(
            error=Error(code=error.code, message=str(error))
        ).model_dump()
    except ValidationError:
        response = Failure(
            error=Error(code="invalid_request", message="Invalid analysis request.")
        ).model_dump()
    sys.stdout.buffer.write(orjson.dumps(response))


if __name__ == "__main__":
    main()

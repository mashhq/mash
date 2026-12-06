"""One JSON request per process; no shell, database path or provider inputs."""

import argparse
import sys
from pathlib import Path

import orjson
from filelock import Timeout
from pydantic import TypeAdapter, ValidationError

from .analysis.models import AnalysisRequest
from .analysis.worker import execute as run_analysis
from .chart import Chart
from .errors import AnalyticsError
from .models import Error, Failure
from .protocol import ChartRequest, ProcessRequest
from .reports.models import ReportInspectRequest, ReportRequest
from .reports.service import execute as execute_report
from .reports.service import inspect as inspect_report
from .schema import describe_schema

MAX_INPUT_BYTES = 257 * 1024 * 1024
REQUEST = TypeAdapter(ProcessRequest)


def execute(request: ProcessRequest, reports_dir: Path | None = None) -> dict:
    if isinstance(request, AnalysisRequest):
        # The Rust host owns the deadline of this single process. SDK callers use
        # their own killable worker, avoiding an orphaned grandchild on host stop.
        result = run_analysis(request)
        return {"ok": True, "result": result.model_dump(mode="json")}
    if isinstance(request, (ReportRequest, ReportInspectRequest)):
        if reports_dir is None:
            raise AnalyticsError(
                "reports_unavailable", "Saved report storage is not configured."
            )
        return {
            "ok": True,
            "result": (
                inspect_report(request, reports_dir)
                if isinstance(request, ReportInspectRequest)
                else execute_report(request, reports_dir, isolated=False)
            ).model_dump(mode="json"),
        }
    if isinstance(request, ChartRequest):
        result = request.result.model_copy(deep=True)
        Chart(result, request.chart)
        result.visualization = request.chart
        result.enforce_byte_limit(request.limits.max_bytes)
        return {"ok": True, "result": result.model_dump(mode="json")}
    return {"ok": True, "result": describe_schema().model_dump(mode="json")}


def main() -> None:
    parser = argparse.ArgumentParser(
        description="Mash Insights analytical JSON runtime"
    )
    parser.add_argument("--reports-dir", type=Path)
    arguments = parser.parse_args()
    try:
        raw = sys.stdin.buffer.read(MAX_INPUT_BYTES + 1)
        if len(raw) > MAX_INPUT_BYTES:
            raise AnalyticsError("input_too_large", "Request exceeds 257 MiB.")
        request = REQUEST.validate_json(raw)
        response = execute(request, arguments.reports_dir)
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
    except (OverflowError, ValueError):
        response = Failure(
            error=Error(
                code="invalid_dataset",
                message="Unable to process the analytical input.",
            )
        ).model_dump()
    except (OSError, Timeout):
        response = Failure(
            error=Error(
                code="report_storage",
                message="Saved report storage is unavailable or busy.",
            )
        ).model_dump()
    sys.stdout.buffer.write(orjson.dumps(response) + b"\n")


if __name__ == "__main__":
    main()

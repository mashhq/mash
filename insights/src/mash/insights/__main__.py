"""One JSON request per process; no shell, database path or provider inputs."""

import argparse
import sys
from pathlib import Path

import duckdb
import orjson
from filelock import Timeout
from pydantic import TypeAdapter, ValidationError

from .analysis.models import AnalysisRequest
from .analysis.worker import execute as run_analysis
from .chart import Chart
from .errors import AnalyticsError
from .models import Error, Failure, PlanRequest, QueryRequest
from .planning import plan_query
from .protocol import ProcessRequest
from .reports.models import ReportInspectRequest, ReportRequest
from .reports.service import execute as execute_report
from .reports.service import inspect as inspect_report
from .schema import describe_schema
from .sdk import connect
from .selection import select_snapshot

MAX_INPUT_BYTES = 257 * 1024 * 1024
REQUEST = TypeAdapter(ProcessRequest)


def execute(request: ProcessRequest, reports_dir: Path | None = None) -> dict:
    if isinstance(request, PlanRequest):
        plan = plan_query(
            request.sql,
            request.parameters,
            selection=request.selection,
            limits=request.limits,
        )
        return {"ok": True, "result": plan.model_dump(mode="json")}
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
    if not isinstance(request, QueryRequest):
        return {"ok": True, "result": describe_schema().model_dump()}
    snapshot = request.snapshot
    if request.selection is not None:
        snapshot = select_snapshot(snapshot, request.selection)
    with connect(snapshot=snapshot) as session:
        result = session.sql(request.sql, request.parameters, limits=request.limits)
        if request.chart is not None:
            Chart(result, request.chart)
            result.visualization = request.chart
        result.enforce_byte_limit(request.limits.max_bytes)
        return {"ok": True, "result": result.model_dump()}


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
    except (duckdb.Error, OverflowError, ValueError):
        response = Failure(
            error=Error(
                code="invalid_snapshot", message="Unable to load the silver snapshot."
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

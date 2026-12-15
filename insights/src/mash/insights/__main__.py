"""One JSON request per process; no shell, database path or provider inputs.

With ``--serve`` the same requests arrive over HTTP from a Mash server and each
still runs in a process of its own (see ``server.py``).
"""

import argparse
import sys
from pathlib import Path

import orjson
from filelock import Timeout
from pydantic import TypeAdapter, ValidationError

from .analysis.models import AnalysisRequest
from .analysis.worker import execute as run_analysis
from .chart_validation import validate_hint
from .errors import AnalyticsError
from .models import Error, Failure
from .protocol import ChartRequest, ProcessRequest
from .questions.models import AnswersRequest, PatternsRequest
from .questions.patterns import execute as find_patterns
from .questions.store import execute as keep_answers
from .questions.store import forget as forget_answers
from .reflection.service import cached as cached_reflection
from .reflection.service import execute as run_reflection
from .reflection.service import prompts as reflection_prompts
from .reflection.writeup_models import (
    ReflectionFactsRequest,
    ReflectionForgetRequest,
    ReflectionForgetResult,
    ReflectionPromptsRequest,
    ReflectionRequest,
)
from .reports.document_lookup import LookupRequest
from .reports.document_lookup import execute as lookup_document
from .reports.document_read import ReadDocument
from .reports.document_read import execute as read_document
from .reports.document_service import DocumentRequest
from .reports.document_service import execute as execute_document
from .reports.models import ReportInspectRequest, ReportRequest
from .reports.reflections import forget as forget_reflections
from .reports.section_service import SectionRequest
from .reports.section_service import execute as execute_section
from .reports.section_store import forget as forget_sections
from .reports.service import execute as execute_report
from .reports.service import inspect as inspect_report
from .schema import describe_schema

MAX_INPUT_BYTES = 257 * 1024 * 1024
REQUEST = TypeAdapter(ProcessRequest)


def execute(request: ProcessRequest, reports_dir: Path | None = None) -> dict:
    if isinstance(request, LookupRequest):
        return {"ok": True, "result": lookup_document(request).model_dump(mode="json")}
    if isinstance(request, PatternsRequest):
        return {"ok": True, "result": find_patterns(request).model_dump(mode="json")}
    if isinstance(request, AnswersRequest):
        if reports_dir is None:
            raise AnalyticsError(
                "reports_unavailable", "Saved report storage is not configured."
            )
        return {
            "ok": True,
            "result": keep_answers(request, reports_dir).model_dump(mode="json"),
        }
    if isinstance(request, AnalysisRequest):
        # The Rust host owns the deadline of this single process. SDK callers use
        # their own killable worker, avoiding an orphaned grandchild on host stop.
        result = run_analysis(request)
        return {"ok": True, "result": result.model_dump(mode="json")}
    if isinstance(request, ReflectionRequest):
        result = run_reflection(request, reports_dir)
        return {"ok": True, "result": result.model_dump(mode="json")}
    if isinstance(request, ReflectionFactsRequest):
        kept = cached_reflection(request, reports_dir)
        return {
            "ok": True,
            "result": None if kept is None else kept.model_dump(mode="json"),
        }
    if isinstance(request, ReflectionPromptsRequest):
        result = reflection_prompts(request, reports_dir)
        return {"ok": True, "result": result.model_dump(mode="json")}
    if isinstance(request, ReflectionForgetRequest):
        # Without saved report storage there is nothing kept to remove.
        removed = (
            0
            if reports_dir is None
            else forget_reflections(
                reports_dir, set(request.chat_ids), set(request.record_ids)
            )
            + forget_sections(
                reports_dir, set(request.chat_ids), set(request.record_ids)
            )
            + forget_answers(
                reports_dir, set(request.chat_ids), set(request.record_ids)
            )
        )
        result = ReflectionForgetResult(removed=removed)
        return {"ok": True, "result": result.model_dump(mode="json")}
    if isinstance(request, ReadDocument):
        if reports_dir is None:
            raise AnalyticsError(
                "reports_unavailable", "Saved report storage is not configured."
            )
        return {
            "ok": True,
            "result": read_document(request, reports_dir).model_dump(mode="json"),
        }
    if isinstance(request, SectionRequest):
        if reports_dir is None:
            raise AnalyticsError(
                "reports_unavailable", "Saved report storage is not configured."
            )
        section = execute_section(request, reports_dir)
        return {
            "ok": True,
            "result": None if section is None else section.model_dump(mode="json"),
        }
    if isinstance(request, DocumentRequest):
        if reports_dir is None:
            raise AnalyticsError(
                "reports_unavailable", "Saved report storage is not configured."
            )
        result = execute_document(request, reports_dir)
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
        validate_hint(result, request.chart)
        result.visualization = request.chart
        result.enforce_byte_limit(request.limits.max_bytes)
        return {"ok": True, "result": result.model_dump(mode="json")}
    return {"ok": True, "result": describe_schema().model_dump(mode="json")}


def respond(raw: bytes, reports_dir: Path | None = None) -> bytes:
    """Answer one encoded request with one encoded response, whatever it holds."""
    try:
        if len(raw) > MAX_INPUT_BYTES:
            raise AnalyticsError("input_too_large", "Request exceeds 257 MiB.")
        request = REQUEST.validate_json(raw)
        response = execute(request, reports_dir)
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
    return orjson.dumps(response) + b"\n"


def main() -> None:
    parser = argparse.ArgumentParser(
        description="Mash Insights analytical JSON runtime"
    )
    parser.add_argument("--reports-dir", type=Path)
    parser.add_argument(
        "--serve",
        metavar="HOST:PORT",
        help="Answer requests over HTTP for a Mash server, one worker process each.",
    )
    parser.add_argument(
        "--reports-root",
        type=Path,
        help="With --serve: where each group's saved reports are kept.",
    )
    arguments = parser.parse_args()
    if arguments.serve is not None:
        from .server import serve

        if arguments.reports_root is None or arguments.reports_dir is not None:
            parser.error("--serve requires --reports-root and takes no --reports-dir")
        serve(arguments.serve, arguments.reports_root)
        return
    if arguments.reports_root is not None:
        parser.error("--reports-root requires --serve")
    sys.stdout.buffer.write(
        respond(sys.stdin.buffer.read(MAX_INPUT_BYTES + 1), arguments.reports_dir)
    )


if __name__ == "__main__":
    main()
